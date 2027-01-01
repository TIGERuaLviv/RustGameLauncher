//! Account-scoped SQLite playtime delta tracking engine (Feature F4).
//!
//! Tracks `playtime_forever` deltas across periodic polls with:
//! - First-poll baseline initialization (`0` delta),
//! - 2-poll monotonic dip protection against transient Steam API glitches,
//! - Newly appearing app heuristic (`<= elapsed_wall_min + 15` credited, else baseline),
//! - Overflow-free `u128` UTC-overlap proportional midnight rollover splitting (DST-safe),
//! - Hard combined daily cap (`<= 1440` minutes/day across all games in deterministic `app_id ASC` order),
//! - Rolling 14-day window aggregation (`[today - 13 ..= today]`) with `tracked_days_count`.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, Days, FixedOffset, NaiveDate, Utc};
use rusqlite::{OptionalExtension, TransactionBehavior, params};

pub use crate::models::SnapshotInput;
use crate::models::{DailyHistorySummary, DailyPlaytimePoint};

use super::{DbError, PulseDb};

/// Maximum total minutes that may be credited to any single local date across all games.
pub const MAX_DAILY_MINUTES: u32 = 1_440;
/// Grace buffer (in minutes) for crediting newly appearing games after baseline.
pub const NEW_APP_GRACE_MINUTES: u64 = 15;

const SECS_PER_DAY: i64 = 86_400;
const MAX_BACKFILL_INTERIOR_DAYS: i64 = 366;

#[derive(Debug)]
struct StoredSnapshot {
    game_name: String,
    playtime_forever_min: u32,
    pending_dip_count: u32,
}

fn resolve_game_name(input_name: &str, prev_name: Option<&str>, app_id: u32) -> String {
    let trimmed = input_name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    if let Some(prev) = prev_name {
        let prev_trimmed = prev.trim();
        if !prev_trimmed.is_empty() {
            return prev_trimmed.to_owned();
        }
    }
    format!("App {app_id}")
}

/// Sanitizes `games` by dropping `app_id == 0` and merging duplicate `app_id` entries
/// deterministically (retaining `max(playtime_forever_mins)` and ordering by `app_id ASC`).
fn sanitize_and_dedup_games(games: &[SnapshotInput]) -> BTreeMap<u32, (String, u32)> {
    let mut deduped: BTreeMap<u32, (String, u32)> = BTreeMap::new();
    for g in games {
        if g.app_id == 0 {
            continue;
        }
        let trimmed = g.name.trim();
        deduped
            .entry(g.app_id)
            .and_modify(|(existing_name, existing_mins)| {
                if g.playtime_forever_mins > *existing_mins {
                    *existing_mins = g.playtime_forever_mins;
                    if !trimmed.is_empty() {
                        *existing_name = trimmed.to_owned();
                    }
                } else if !trimmed.is_empty()
                    && (g.playtime_forever_mins == *existing_mins || existing_name.is_empty())
                {
                    *existing_name = trimmed.to_owned();
                }
            })
            .or_insert_with(|| (trimmed.to_owned(), g.playtime_forever_mins));
    }
    deduped
}

fn local_day_start_utc(date: NaiveDate, offset_secs: i32) -> Result<i64, DbError> {
    let midnight = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| DbError::InvalidInput(format!("invalid midnight for date {date}")))?;
    midnight
        .and_utc()
        .timestamp()
        .checked_sub(i64::from(offset_secs))
        .ok_or_else(|| DbError::InvalidInput(format!("timestamp overflow for date {date}")))
}

/// Partitions `raw_delta` across local calendar dates intersected by `[prev_poll_utc, now_ts]`
/// proportional to UTC overlap seconds using overflow-free `u128` arithmetic.
fn allocate_delta_across_dates(
    prev_poll_utc: i64,
    prev_poll_offset_secs: i32,
    now_ts: i64,
    local_offset_secs: i32,
    curr_offset: FixedOffset,
    curr_local_date: NaiveDate,
    raw_delta: u32,
) -> Result<Vec<(NaiveDate, u32)>, DbError> {
    if raw_delta == 0 {
        return Ok(Vec::new());
    }

    let prev_offset = FixedOffset::east_opt(prev_poll_offset_secs).unwrap_or(curr_offset);
    let prev_dt = DateTime::from_timestamp(prev_poll_utc, 0).ok_or_else(|| {
        DbError::CorruptData(format!("invalid prev_poll_utc timestamp: {prev_poll_utc}"))
    })?;
    let prev_local_date = prev_dt.with_timezone(&prev_offset).date_naive();

    // Same local day (including DST fall-back/spring-forward) or westward cross-midnight jump.
    if prev_local_date >= curr_local_date {
        return Ok(vec![(curr_local_date, raw_delta)]);
    }

    let raw_start_date = prev_dt.with_timezone(&curr_offset).date_naive();
    let d0 = raw_start_date.max(prev_local_date);
    let dn = curr_local_date;
    if d0 >= dn {
        return Ok(vec![(dn, raw_delta)]);
    }

    let d0_next = d0
        .succ_opt()
        .ok_or_else(|| DbError::InvalidInput(format!("date overflow after {d0}")))?;
    let d0_end = local_day_start_utc(d0_next, local_offset_secs)?;
    let dn_start = local_day_start_utc(dn, local_offset_secs)?;

    let elapsed_secs_i128 = i128::from(now_ts) - i128::from(prev_poll_utc);
    if elapsed_secs_i128 <= 0 || d0_end <= prev_poll_utc || dn_start < d0_end || now_ts < dn_start {
        return Ok(vec![(dn, raw_delta)]);
    }

    let elapsed_secs_u128 = elapsed_secs_i128 as u128;
    let first_overlap = (i128::from(d0_end) - i128::from(prev_poll_utc)) as u128;
    let interior_count = dn.signed_duration_since(d0).num_days() - 1;
    let last_overlap = (i128::from(now_ts) - i128::from(dn_start)) as u128;

    let delta_128 = u128::from(raw_delta);
    let first_share = ((delta_128 * first_overlap) / elapsed_secs_u128) as u32;
    let interior_share = if interior_count > 0 {
        ((delta_128 * u128::from(SECS_PER_DAY as u64)) / elapsed_secs_u128) as u32
    } else {
        0
    };
    let last_share = ((delta_128 * last_overlap) / elapsed_secs_u128) as u32;

    let floor_sum = u128::from(first_share)
        + (interior_count as u128) * u128::from(interior_share)
        + u128::from(last_share);
    let remainder = delta_128.saturating_sub(floor_sum) as u32;

    // Assign integer division remainder to the latest date with strictly positive UTC overlap.
    let remainder_date = if last_overlap > 0 {
        dn
    } else if interior_count > 0 {
        dn.pred_opt()
            .ok_or_else(|| DbError::InvalidInput(format!("date underflow before {dn}")))?
    } else {
        d0
    };

    let mut buckets = Vec::new();

    let d0_amount = first_share.saturating_add(if remainder_date == d0 { remainder } else { 0 });
    if d0_amount > 0 {
        buckets.push((d0, d0_amount));
    }

    if interior_count > 0 {
        let last_interior = dn
            .pred_opt()
            .ok_or_else(|| DbError::InvalidInput(format!("date underflow before {dn}")))?;

        if interior_share > 0 {
            let emit_count = interior_count.min(MAX_BACKFILL_INTERIOR_DAYS);
            let first_emitted = last_interior
                .checked_sub_days(Days::new((emit_count - 1) as u64))
                .ok_or_else(|| {
                    DbError::InvalidInput(format!("date underflow before {last_interior}"))
                })?;

            for offset in 0..emit_count {
                let day = first_emitted
                    .checked_add_days(Days::new(offset as u64))
                    .ok_or_else(|| {
                        DbError::InvalidInput(format!("date overflow after {first_emitted}"))
                    })?;
                let day_amount = interior_share.saturating_add(if day == remainder_date {
                    remainder
                } else {
                    0
                });
                if day_amount > 0 {
                    buckets.push((day, day_amount));
                }
            }
        } else if remainder > 0 && remainder_date == last_interior {
            buckets.push((last_interior, remainder));
        }
    }

    let dn_amount = last_share.saturating_add(if remainder_date == dn { remainder } else { 0 });
    if dn_amount > 0 {
        buckets.push((dn, dn_amount));
    }

    Ok(buckets)
}

impl PulseDb {
    /// Diffs `games` against persisted `playtime_snapshots` for `steam_id64`, updates snapshots,
    /// partitions any positive deltas across local calendar dates, enforces the hard
    /// `<= 1440` min/day combined cap, and returns the exact total minutes credited.
    pub fn record_playtime_snapshot(
        &mut self,
        steam_id64: u64,
        now_utc: DateTime<Utc>,
        local_offset_secs: i32,
        games: &[SnapshotInput],
    ) -> Result<u32, DbError> {
        let curr_offset = FixedOffset::east_opt(local_offset_secs).ok_or_else(|| {
            DbError::InvalidInput(format!(
                "local_offset_secs {local_offset_secs} out of range -86399..=86399"
            ))
        })?;

        let now_ts = now_utc.timestamp();
        let curr_local_date = now_utc.with_timezone(&curr_offset).date_naive();
        let curr_local_date_str = curr_local_date.format("%Y-%m-%d").to_string();
        let deduped = sanitize_and_dedup_games(games);
        let steam_id = steam_id64.to_string();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let meta: Option<(i64, i32)> = tx
            .query_row(
                "SELECT last_poll_utc, last_poll_offset_secs
                 FROM tracking_meta
                 WHERE steam_id = ?1",
                params![steam_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        // First poll for this account: initialize baseline with 0 delta.
        let Some((prev_poll_utc, prev_poll_offset_secs)) = meta else {
            tx.execute(
                "INSERT INTO tracking_meta (
                     steam_id,
                     baseline_initialized_at_utc,
                     baseline_date_local,
                     last_poll_utc,
                     last_poll_offset_secs
                 ) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    steam_id,
                    now_ts,
                    curr_local_date_str,
                    now_ts,
                    local_offset_secs
                ],
            )?;

            for (app_id, (input_name, forever_mins)) in &deduped {
                let effective_name = resolve_game_name(input_name, None, *app_id);
                tx.execute(
                    "INSERT INTO playtime_snapshots (
                         steam_id, app_id, game_name, playtime_forever_min,
                         updated_at_utc, pending_dip_min, pending_dip_count
                     ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, 0)",
                    params![steam_id, *app_id, effective_name, *forever_mins, now_ts],
                )?;
            }

            tx.commit()?;
            return Ok(0);
        };

        // Backward or identical timestamp: leave state untouched so pending playtime is not lost.
        if now_ts <= prev_poll_utc {
            tx.commit()?;
            return Ok(0);
        }

        let elapsed_secs_u128 = (i128::from(now_ts) - i128::from(prev_poll_utc)) as u128;
        let elapsed_wall_min = elapsed_secs_u128.div_ceil(60);
        let new_app_threshold = elapsed_wall_min.saturating_add(u128::from(NEW_APP_GRACE_MINUTES));

        let existing: HashMap<u32, StoredSnapshot> = {
            let mut stmt = tx.prepare(
                "SELECT app_id, game_name, playtime_forever_min, pending_dip_count
                 FROM playtime_snapshots
                 WHERE steam_id = ?1",
            )?;
            let rows = stmt.query_map(params![steam_id], |r| {
                let app_id: u32 = r.get(0)?;
                let game_name: String = r.get(1)?;
                let playtime_forever_min: u32 = r.get(2)?;
                let pending_dip_count: u32 = r.get(3)?;
                Ok((
                    app_id,
                    StoredSnapshot {
                        game_name,
                        playtime_forever_min,
                        pending_dip_count,
                    },
                ))
            })?;
            let mut map = HashMap::new();
            for row in rows {
                let (app_id, snap) = row?;
                map.insert(app_id, snap);
            }
            map
        };

        let mut day_totals: HashMap<NaiveDate, u32> = HashMap::new();
        let mut total_credited: u32 = 0;

        for (app_id, (input_name, new_forever)) in &deduped {
            let (effective_name, raw_delta) = if let Some(prev) = existing.get(app_id) {
                let name = resolve_game_name(input_name, Some(&prev.game_name), *app_id);
                if *new_forever > prev.playtime_forever_min {
                    let delta = *new_forever - prev.playtime_forever_min;
                    tx.execute(
                        "UPDATE playtime_snapshots
                         SET game_name = ?1,
                             playtime_forever_min = ?2,
                             updated_at_utc = ?3,
                             pending_dip_min = NULL,
                             pending_dip_count = 0
                         WHERE steam_id = ?4 AND app_id = ?5",
                        params![name, *new_forever, now_ts, steam_id, *app_id],
                    )?;
                    (name, delta)
                } else if *new_forever == prev.playtime_forever_min {
                    if prev.pending_dip_count != 0 || prev.game_name != name {
                        tx.execute(
                            "UPDATE playtime_snapshots
                             SET game_name = ?1,
                                 updated_at_utc = ?2,
                                 pending_dip_min = NULL,
                                 pending_dip_count = 0
                             WHERE steam_id = ?3 AND app_id = ?4",
                            params![name, now_ts, steam_id, *app_id],
                        )?;
                    }
                    (name, 0)
                } else if prev.pending_dip_count == 0 {
                    // 1st consecutive lower reading: retain high-water mark to avoid double-counting.
                    tx.execute(
                        "UPDATE playtime_snapshots
                         SET game_name = ?1,
                             updated_at_utc = ?2,
                             pending_dip_min = ?3,
                             pending_dip_count = 1
                         WHERE steam_id = ?4 AND app_id = ?5",
                        params![name, now_ts, *new_forever, steam_id, *app_id],
                    )?;
                    (name, 0)
                } else {
                    // 2nd consecutive lower reading: confirm rollback so future play resumes tracking.
                    tx.execute(
                        "UPDATE playtime_snapshots
                         SET game_name = ?1,
                             playtime_forever_min = ?2,
                             updated_at_utc = ?3,
                             pending_dip_min = NULL,
                             pending_dip_count = 0
                         WHERE steam_id = ?4 AND app_id = ?5",
                        params![name, *new_forever, now_ts, steam_id, *app_id],
                    )?;
                    (name, 0)
                }
            } else {
                let name = resolve_game_name(input_name, None, *app_id);
                let delta = if u128::from(*new_forever) <= new_app_threshold {
                    *new_forever
                } else {
                    0
                };
                tx.execute(
                    "INSERT INTO playtime_snapshots (
                         steam_id, app_id, game_name, playtime_forever_min,
                         updated_at_utc, pending_dip_min, pending_dip_count
                     ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, 0)",
                    params![steam_id, *app_id, name, *new_forever, now_ts],
                )?;
                (name, delta)
            };

            if raw_delta == 0 {
                continue;
            }

            let allocations = allocate_delta_across_dates(
                prev_poll_utc,
                prev_poll_offset_secs,
                now_ts,
                local_offset_secs,
                curr_offset,
                curr_local_date,
                raw_delta,
            )?;

            for (date, share) in allocations {
                if share == 0 {
                    continue;
                }
                let date_str = date.format("%Y-%m-%d").to_string();
                let current_total = if let Some(&cached) = day_totals.get(&date) {
                    cached
                } else {
                    let db_sum: i64 = tx.query_row(
                        "SELECT COALESCE(SUM(minutes), 0)
                         FROM daily_playtime
                         WHERE steam_id = ?1 AND date_local = ?2",
                        params![steam_id, date_str],
                        |r| r.get(0),
                    )?;
                    let clamped = db_sum.max(0).min(i64::from(u32::MAX)) as u32;
                    day_totals.insert(date, clamped);
                    clamped
                };

                let remaining = MAX_DAILY_MINUTES.saturating_sub(current_total);
                let credited = share.min(remaining);
                if credited == 0 {
                    continue;
                }

                tx.execute(
                    "INSERT INTO daily_playtime (steam_id, date_local, app_id, game_name, minutes)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(steam_id, date_local, app_id) DO UPDATE SET
                         minutes = daily_playtime.minutes + excluded.minutes,
                         game_name = CASE
                             WHEN excluded.game_name != '' THEN excluded.game_name
                             ELSE daily_playtime.game_name
                         END",
                    params![steam_id, date_str, *app_id, effective_name, credited],
                )?;

                day_totals.insert(date, current_total.saturating_add(credited));
                total_credited = total_credited.saturating_add(credited);
            }
        }

        tx.execute(
            "UPDATE tracking_meta
             SET last_poll_utc = ?1, last_poll_offset_secs = ?2
             WHERE steam_id = ?3",
            params![now_ts, local_offset_secs, steam_id],
        )?;

        tx.commit()?;
        Ok(total_credited)
    }

    /// Queries the rolling 14-day local playtime history (`[today_local - 13 ..= today_local]`)
    /// for `steam_id64`, returning exactly 14 ordered [`DailyPlaytimePoint`] entries and
    /// `tracked_days_count` in `0..=14`.
    pub fn query_last_14_days(
        &self,
        steam_id64: u64,
        today_local: NaiveDate,
    ) -> Result<DailyHistorySummary, DbError> {
        let start_date = today_local.checked_sub_days(Days::new(13)).ok_or_else(|| {
            DbError::InvalidInput("today_local too close to NaiveDate::MIN".to_owned())
        })?;
        let steam_id = steam_id64.to_string();
        let start_str = start_date.format("%Y-%m-%d").to_string();
        let end_str = today_local.format("%Y-%m-%d").to_string();

        let baseline_str: Option<String> = self
            .conn
            .query_row(
                "SELECT baseline_date_local FROM tracking_meta WHERE steam_id = ?1",
                params![steam_id],
                |r| r.get(0),
            )
            .optional()?;

        let tracked_days_count = match baseline_str {
            None => 0_u8,
            Some(raw) => {
                let baseline_date = NaiveDate::parse_from_str(&raw, "%Y-%m-%d").map_err(|err| {
                    DbError::CorruptData(format!(
                        "invalid baseline_date_local '{raw}' in tracking_meta: {err}"
                    ))
                })?;
                if today_local < baseline_date {
                    0_u8
                } else {
                    (today_local
                        .signed_duration_since(baseline_date)
                        .num_days()
                        .saturating_add(1))
                    .clamp(0, 14) as u8
                }
            }
        };

        let mut grouped: HashMap<NaiveDate, Vec<(String, u32)>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT date_local, game_name, minutes
                 FROM daily_playtime
                 WHERE steam_id = ?1
                   AND date_local >= ?2
                   AND date_local <= ?3
                   AND minutes > 0
                 ORDER BY date_local ASC, minutes DESC, game_name ASC, app_id ASC",
            )?;
            let mut rows = stmt.query(params![steam_id, start_str, end_str])?;
            while let Some(row) = rows.next()? {
                let date_str: String = row.get(0)?;
                let game_name: String = row.get(1)?;
                let minutes: u32 = row.get(2)?;
                let date = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d").map_err(|err| {
                    DbError::CorruptData(format!(
                        "invalid date_local '{date_str}' in daily_playtime: {err}"
                    ))
                })?;
                grouped.entry(date).or_default().push((game_name, minutes));
            }
        }

        let mut days = Vec::with_capacity(14);
        for offset in 0..14_u64 {
            let date = start_date
                .checked_add_days(Days::new(offset))
                .ok_or_else(|| DbError::CorruptData("date overflow in 14-day window".to_owned()))?;
            let mut top_games = grouped.remove(&date).unwrap_or_default();
            top_games.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let minutes = top_games
                .iter()
                .fold(0_u32, |acc, &(_, m)| acc.saturating_add(m));
            top_games.truncate(3);
            top_games.shrink_to_fit();
            days.push(DailyPlaytimePoint {
                date,
                minutes,
                top_games,
                is_estimated: false,
            });
        }

        Ok(DailyHistorySummary {
            days,
            tracked_days_count,
        })
    }

    /// Queries 28-day heatmap history (`[today_local - 27 ..= today_local]`),
    /// week-over-week playtime totals, current gaming streak (allowing today to still be 0
    /// if yesterday was active), and longest recorded streak.
    pub fn query_playtime_analytics(
        &self,
        steam_id64: u64,
        today_local: NaiveDate,
    ) -> Result<crate::models::PlaytimeAnalytics, DbError> {
        let start_date = today_local.checked_sub_days(Days::new(27)).ok_or_else(|| {
            DbError::InvalidInput("today_local too close to NaiveDate::MIN".to_owned())
        })?;
        let steam_id = steam_id64.to_string();
        let start_str = start_date.format("%Y-%m-%d").to_string();
        let end_str = today_local.format("%Y-%m-%d").to_string();

        let mut grouped: HashMap<NaiveDate, Vec<(String, u32)>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT date_local, game_name, minutes
                 FROM daily_playtime
                 WHERE steam_id = ?1
                   AND date_local >= ?2
                   AND date_local <= ?3
                   AND minutes > 0
                 ORDER BY date_local ASC, minutes DESC, game_name ASC, app_id ASC",
            )?;
            let mut rows = stmt.query(params![steam_id, start_str, end_str])?;
            while let Some(row) = rows.next()? {
                let date_str: String = row.get(0)?;
                let game_name: String = row.get(1)?;
                let minutes: u32 = row.get(2)?;
                let date = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d").map_err(|err| {
                    DbError::CorruptData(format!(
                        "invalid date_local '{date_str}' in daily_playtime: {err}"
                    ))
                })?;
                grouped.entry(date).or_default().push((game_name, minutes));
            }
        }

        let mut heatmap_28_days = Vec::with_capacity(28);
        for offset in 0..28_u64 {
            let date = start_date
                .checked_add_days(Days::new(offset))
                .ok_or_else(|| DbError::CorruptData("date overflow in 28-day window".to_owned()))?;
            let mut top_games = grouped.remove(&date).unwrap_or_default();
            top_games.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let minutes = top_games
                .iter()
                .fold(0_u32, |acc, &(_, m)| acc.saturating_add(m));
            top_games.truncate(3);
            top_games.shrink_to_fit();
            heatmap_28_days.push(DailyPlaytimePoint {
                date,
                minutes,
                top_games,
                is_estimated: false,
            });
        }

        let prev_week_mins = heatmap_28_days[14..21]
            .iter()
            .fold(0_u32, |acc, d| acc.saturating_add(d.minutes));
        let this_week_mins = heatmap_28_days[21..28]
            .iter()
            .fold(0_u32, |acc, d| acc.saturating_add(d.minutes));

        let mut monthly = [0_u32; 12];
        let mut daily = [0_u32; 31];
        let mut active_dates: Vec<NaiveDate> = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT date_local,SUM(minutes)
                 FROM daily_playtime
                 WHERE steam_id = ?1
                 GROUP BY date_local
                 HAVING SUM(minutes) > 0
                 ORDER BY date_local ASC",
            )?;
            let mut rows = stmt.query(params![steam_id])?;
            while let Some(row) = rows.next()? {
                let date_str: String = row.get(0)?;
                if let Ok(d) = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d") {
                    if d <= today_local {
                        let mins_i64: i64 = row.get(1)?;
                        let mins = mins_i64.max(0).min(i64::from(u32::MAX)) as u32;
                        let days_ago = today_local.signed_duration_since(d).num_days();
                        if (0..=30).contains(&days_ago) {
                            let idx = 30 - days_ago as usize;
                            daily[idx] = daily[idx].saturating_add(mins);
                        }
                        let months_ago = (today_local.year() - d.year()) * 12
                            + (today_local.month() as i32 - d.month() as i32);
                        if (0..=11).contains(&months_ago) {
                            let idx = 11 - months_ago as usize;
                            monthly[idx] = monthly[idx].saturating_add(mins);
                        }
                    }
                    active_dates.push(d);
                }
            }
        }

        let mut longest_streak_days: u32 = 0;
        let mut run: u32 = 0;
        let mut prev_date: Option<NaiveDate> = None;
        for &d in &active_dates {
            if let Some(prev) = prev_date
                && d.signed_duration_since(prev).num_days() == 1
            {
                run = run.saturating_add(1);
            } else {
                run = 1;
            }
            if run > longest_streak_days {
                longest_streak_days = run;
            }
            prev_date = Some(d);
        }

        let mut current_streak_days: u32 = 0;
        if let Some(&last_active) = active_dates.last() {
            let days_since = today_local.signed_duration_since(last_active).num_days();
            // Allow grace when today has no logged play yet as long as yesterday was active.
            if days_since == 0 || days_since == 1 {
                let mut cur_run = 1_u32;
                let mut expected = last_active;
                for &d in active_dates.iter().rev().skip(1) {
                    if expected.signed_duration_since(d).num_days() == 1 {
                        cur_run = cur_run.saturating_add(1);
                        expected = d;
                    } else {
                        break;
                    }
                }
                current_streak_days = cur_run;
            }
        }

        Ok(crate::models::PlaytimeAnalytics {
            monthly,
            daily,
            current_streak_days,
            longest_streak_days,
            this_week_mins,
            prev_week_mins,
            heatmap_28_days,
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    const SID_A: u64 = 76_561_197_960_435_530;
    const SID_B: u64 = 76_561_197_960_435_531;

    fn utc(y: i32, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, hh, mm, ss).unwrap()
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn snap(app_id: u32, name: &str, mins: u32) -> SnapshotInput {
        SnapshotInput {
            app_id,
            name: name.to_owned(),
            playtime_forever_mins: mins,
        }
    }

    fn minutes_on(summary: &DailyHistorySummary, d: NaiveDate) -> u32 {
        summary
            .days
            .iter()
            .find(|p| p.date == d)
            .map_or(0, |p| p.minutes)
    }

    #[test]
    fn invalid_local_offset_rejected() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = utc(2026, 12, 27, 12, 0, 0);

        for bad in [-86_400_i32, 86_400, i32::MIN, i32::MAX] {
            assert!(matches!(
                db.record_playtime_snapshot(SID_A, t0, bad, &[]),
                Err(DbError::InvalidInput(_))
            ));
        }

        // Verify no mutation occurred on rejected offsets.
        let history = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        assert_eq!(history.tracked_days_count, 0);

        // Exact valid boundary offsets succeed.
        let mut db_neg = PulseDb::open_in_memory().unwrap();
        assert_eq!(
            db_neg
                .record_playtime_snapshot(SID_A, t0, -86_399, &[])
                .unwrap(),
            0
        );
        let mut db_pos = PulseDb::open_in_memory().unwrap();
        assert_eq!(
            db_pos
                .record_playtime_snapshot(SID_A, t0, 86_399, &[])
                .unwrap(),
            0
        );
    }

    #[test]
    fn query_before_baseline_returns_14_zero_days() {
        let db = PulseDb::open_in_memory().unwrap();
        let summary = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();

        assert_eq!(summary.tracked_days_count, 0);
        assert_eq!(summary.days.len(), 14);
        assert_eq!(summary.days[0].date, date(2026, 12, 14));
        assert_eq!(summary.days[13].date, date(2026, 12, 27));
        assert!(
            summary
                .days
                .iter()
                .all(|p| p.minutes == 0 && p.top_games.is_empty())
        );
    }

    #[test]
    fn first_poll_sets_baseline_with_zero_delta() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = utc(2026, 12, 27, 10, 0, 0);

        let credited = db
            .record_playtime_snapshot(
                SID_A,
                t0,
                0,
                &[
                    snap(1_145_350, "Hades II", 10_000),
                    snap(1_245_620, "Elden Ring", 25_000),
                ],
            )
            .unwrap();
        assert_eq!(credited, 0);

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        assert_eq!(summary.tracked_days_count, 1);
        assert!(summary.days.iter().all(|d| d.minutes == 0));
    }

    #[test]
    fn same_day_multiple_polls_accumulate_and_sort_top_games() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = utc(2026, 12, 27, 10, 0, 0);
        let t1 = utc(2026, 12, 27, 11, 0, 0);
        let t2 = utc(2026, 12, 27, 12, 0, 0);

        db.record_playtime_snapshot(
            SID_A,
            t0,
            0,
            &[
                snap(1_145_350, "Hades II", 100),
                snap(1_245_620, "Elden Ring", 200),
                snap(1_091_500, "Cyberpunk 2077", 300),
            ],
        )
        .unwrap();

        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                t1,
                0,
                &[
                    snap(1_145_350, "Hades II", 130),
                    snap(1_245_620, "Elden Ring", 245),
                    snap(1_091_500, "Cyberpunk 2077", 300),
                ],
            )
            .unwrap(),
            75
        );

        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                t2,
                0,
                &[
                    snap(1_145_350, "Hades II", 150),
                    snap(1_245_620, "Elden Ring", 245),
                    snap(1_091_500, "Cyberpunk 2077", 350),
                ],
            )
            .unwrap(),
            70
        );

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        let today = &summary.days[13];
        assert_eq!(today.minutes, 145);
        assert_eq!(
            today.top_games,
            vec![
                ("Cyberpunk 2077".to_owned(), 50),
                ("Hades II".to_owned(), 50),
                ("Elden Ring".to_owned(), 45),
            ]
        );
    }

    #[test]
    fn backward_and_same_timestamp_return_zero_and_preserve_state() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = DateTime::from_timestamp(1_000, 0).unwrap();
        let t_back = DateTime::from_timestamp(900, 0).unwrap();
        let t_fwd = DateTime::from_timestamp(1_900, 0).unwrap();

        db.record_playtime_snapshot(SID_A, t0, 0, &[snap(730, "CS2", 100)])
            .unwrap();
        assert_eq!(
            db.record_playtime_snapshot(SID_A, t0, 0, &[snap(730, "CS2", 115)])
                .unwrap(),
            0
        );
        assert_eq!(
            db.record_playtime_snapshot(SID_A, t_back, 0, &[snap(730, "CS2", 115)])
                .unwrap(),
            0
        );
        // Once time advances, the 15 minutes played are still properly credited.
        assert_eq!(
            db.record_playtime_snapshot(SID_A, t_fwd, 0, &[snap(730, "CS2", 115)])
                .unwrap(),
            15
        );
    }

    #[test]
    fn negative_delta_transient_dip_no_double_count() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 10, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();

        // Single transient dip to 70 must not lower the stored high-water mark.
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 10, 15, 0),
                0,
                &[snap(730, "CS2", 70)],
            )
            .unwrap(),
            0
        );
        // Recovery to 100 yields 0 (not +30!).
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 10, 30, 0),
                0,
                &[snap(730, "CS2", 100)],
            )
            .unwrap(),
            0
        );
        // Rise to 112 yields exact +12 (not +42!).
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 10, 45, 0),
                0,
                &[snap(730, "CS2", 112)],
            )
            .unwrap(),
            12
        );
    }

    #[test]
    fn negative_delta_two_consecutive_dips_rebaselines() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 10, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();

        // Poll 2: first lower reading (pending).
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 10, 15, 0),
                0,
                &[snap(730, "CS2", 70)],
            )
            .unwrap(),
            0
        );
        // Poll 3: second consecutive lower reading (confirms rebaseline to 70).
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 10, 30, 0),
                0,
                &[snap(730, "CS2", 70)],
            )
            .unwrap(),
            0
        );
        // Poll 4: play rises from 70 -> 85 (+15 credited).
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 10, 45, 0),
                0,
                &[snap(730, "CS2", 85)],
            )
            .unwrap(),
            15
        );
    }

    #[test]
    fn new_app_after_baseline_credit_vs_baseline_heuristic() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = utc(2026, 12, 27, 10, 0, 0);
        let t1 = utc(2026, 12, 27, 10, 15, 0); // elapsed = 15m -> threshold = 30m
        let t2 = utc(2026, 12, 27, 10, 30, 0);

        db.record_playtime_snapshot(SID_A, t0, 0, &[snap(1, "Old Game", 500)])
            .unwrap();

        let credited = db
            .record_playtime_snapshot(
                SID_A,
                t1,
                0,
                &[
                    snap(1, "Old Game", 500),
                    snap(2, "New Credited", 30), // <= 30 -> credited
                    snap(3, "New Baseline", 31), // > 30 -> baselined (0)
                ],
            )
            .unwrap();
        assert_eq!(credited, 30);

        // Next poll credits App 3's subsequent +10m normally.
        let credited_next = db
            .record_playtime_snapshot(
                SID_A,
                t2,
                0,
                &[
                    snap(1, "Old Game", 500),
                    snap(2, "New Credited", 30),
                    snap(3, "New Baseline", 41),
                ],
            )
            .unwrap();
        assert_eq!(credited_next, 10);
    }

    #[test]
    fn duplicate_and_zero_app_id_sanitized() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = utc(2026, 12, 27, 10, 0, 0);
        let t1 = utc(2026, 12, 27, 10, 30, 0);

        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                t0,
                0,
                &[
                    snap(0, "Bogus Zero", 60),
                    snap(730, "CS2", 100),
                    snap(730, "CS2", 120),
                ],
            )
            .unwrap(),
            0
        );

        let credited = db
            .record_playtime_snapshot(
                SID_A,
                t1,
                0,
                &[
                    snap(0, "Bogus Zero", 90),
                    snap(730, "CS2", 135),
                    snap(730, "CS2", 130),
                ],
            )
            .unwrap();
        assert_eq!(credited, 15);
    }

    #[test]
    fn midnight_rollover_exact_split_utc_and_non_zero_offset() {
        // UTC+2 (+7200): 2026-12-27 23:50+02 (= 21:50Z) -> 2026-12-28 00:05+02 (= 22:05Z)
        let mut db_pos = PulseDb::open_in_memory().unwrap();
        db_pos
            .record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 21, 50, 0),
                7_200,
                &[snap(730, "CS2", 100)],
            )
            .unwrap();
        assert_eq!(
            db_pos
                .record_playtime_snapshot(
                    SID_A,
                    utc(2026, 12, 27, 22, 5, 0),
                    7_200,
                    &[snap(730, "CS2", 115)],
                )
                .unwrap(),
            15
        );
        let sum_pos = db_pos
            .query_last_14_days(SID_A, date(2026, 12, 28))
            .unwrap();
        assert_eq!(minutes_on(&sum_pos, date(2026, 12, 27)), 10);
        assert_eq!(minutes_on(&sum_pos, date(2026, 12, 28)), 5);

        // UTC-5 (-18000): 2026-12-27 23:50-05 (= Dec 28 04:50Z) -> 2026-12-28 00:05-05 (= Dec 28 05:05Z)
        let mut db_neg = PulseDb::open_in_memory().unwrap();
        db_neg
            .record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 28, 4, 50, 0),
                -18_000,
                &[snap(730, "CS2", 100)],
            )
            .unwrap();
        assert_eq!(
            db_neg
                .record_playtime_snapshot(
                    SID_A,
                    utc(2026, 12, 28, 5, 5, 0),
                    -18_000,
                    &[snap(730, "CS2", 115)],
                )
                .unwrap(),
            15
        );
        let sum_neg = db_neg
            .query_last_14_days(SID_A, date(2026, 12, 28))
            .unwrap();
        assert_eq!(minutes_on(&sum_neg, date(2026, 12, 27)), 10);
        assert_eq!(minutes_on(&sum_neg, date(2026, 12, 28)), 5);
    }

    #[test]
    fn midnight_rollover_remainder_goes_to_curr_date() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 23, 50, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 28, 0, 5, 0),
                0,
                &[snap(730, "CS2", 110)],
            )
            .unwrap(),
            10
        );

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 28)).unwrap();
        assert_eq!(minutes_on(&summary, date(2026, 12, 27)), 6);
        assert_eq!(minutes_on(&summary, date(2026, 12, 28)), 4);
    }

    #[test]
    fn exact_midnight_boundary_does_not_leak_to_next_day() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 23, 50, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 28, 0, 0, 0),
                0,
                &[snap(730, "CS2", 110)],
            )
            .unwrap(),
            10
        );

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 28)).unwrap();
        assert_eq!(minutes_on(&summary, date(2026, 12, 27)), 10);
        assert_eq!(minutes_on(&summary, date(2026, 12, 28)), 0);
    }

    #[test]
    fn multi_day_3_day_and_10_day_proportional_split() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 25, 12, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 12, 0, 0),
                0,
                &[snap(730, "CS2", 200)],
            )
            .unwrap(),
            100
        );

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        assert_eq!(minutes_on(&summary, date(2026, 12, 25)), 25);
        assert_eq!(minutes_on(&summary, date(2026, 12, 26)), 50);
        assert_eq!(minutes_on(&summary, date(2026, 12, 27)), 25);

        // 10-day exact span: Dec 15 00:00Z -> Dec 25 00:00Z, delta = 1000m -> 100m on each of Dec 15..=Dec 24.
        let mut db10 = PulseDb::open_in_memory().unwrap();
        db10.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 15, 0, 0, 0),
            0,
            &[snap(730, "CS2", 10)],
        )
        .unwrap();
        assert_eq!(
            db10.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 25, 0, 0, 0),
                0,
                &[snap(730, "CS2", 1_010)],
            )
            .unwrap(),
            1_000
        );
        let sum10 = db10.query_last_14_days(SID_A, date(2026, 12, 25)).unwrap();
        for d in 15..=24 {
            assert_eq!(minutes_on(&sum10, date(2026, 12, d)), 100);
        }
        assert_eq!(minutes_on(&sum10, date(2026, 12, 25)), 0);
    }

    #[test]
    fn dst_fallback_same_day_and_across_midnight() {
        // Same local day fall-back: 2026-11-01 00:30 -04:00 (04:30Z) -> 01:30 -05:00 (06:30Z)
        let mut db_same = PulseDb::open_in_memory().unwrap();
        db_same
            .record_playtime_snapshot(
                SID_A,
                utc(2026, 11, 1, 4, 30, 0),
                -14_400,
                &[snap(730, "CS2", 100)],
            )
            .unwrap();
        assert_eq!(
            db_same
                .record_playtime_snapshot(
                    SID_A,
                    utc(2026, 11, 1, 6, 30, 0),
                    -18_000,
                    &[snap(730, "CS2", 220)],
                )
                .unwrap(),
            120
        );
        let sum_same = db_same
            .query_last_14_days(SID_A, date(2026, 11, 1))
            .unwrap();
        assert_eq!(minutes_on(&sum_same, date(2026, 10, 31)), 0);
        assert_eq!(minutes_on(&sum_same, date(2026, 11, 1)), 120);

        // Cross-midnight fall-back: 2026-11-01 00:30 -04:00 (04:30Z) -> 2026-11-02 00:30 -05:00 (05:30Z)
        // Total real elapsed = 25 hours (90,000s): 24.5h on Nov 1, 0.5h on Nov 2.
        let mut db_cross = PulseDb::open_in_memory().unwrap();
        db_cross
            .record_playtime_snapshot(
                SID_A,
                utc(2026, 11, 1, 4, 30, 0),
                -14_400,
                &[snap(730, "CS2", 100)],
            )
            .unwrap();
        assert_eq!(
            db_cross
                .record_playtime_snapshot(
                    SID_A,
                    utc(2026, 11, 2, 5, 30, 0),
                    -18_000,
                    &[snap(730, "CS2", 150)],
                )
                .unwrap(),
            50
        );
        let sum_cross = db_cross
            .query_last_14_days(SID_A, date(2026, 11, 2))
            .unwrap();
        assert_eq!(minutes_on(&sum_cross, date(2026, 11, 1)), 49);
        assert_eq!(minutes_on(&sum_cross, date(2026, 11, 2)), 1);
    }

    #[test]
    fn offline_burst_single_day_clamped_to_1440() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 10, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();
        // Record 200m normally.
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 13, 20, 0),
                0,
                &[snap(730, "CS2", 300)],
            )
            .unwrap(),
            200
        );
        // Offline sync burst of +2000m 15m later clamps to remaining 1240m (day total = 1440m).
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 13, 35, 0),
                0,
                &[snap(730, "CS2", 2_300)],
            )
            .unwrap(),
            1_240
        );
        // Subsequent +10m on same capped day credits 0 while still advancing snapshot to 2310.
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 13, 50, 0),
                0,
                &[snap(730, "CS2", 2_310)],
            )
            .unwrap(),
            0
        );
        // Next day tracks cleanly from 2310 -> 2330 without re-crediting dropped excess.
        assert_eq!(
            db.record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 28, 12, 0, 0),
                0,
                &[snap(730, "CS2", 2_330)],
            )
            .unwrap(),
            11 // Dec 27 capped (0), Dec 28 gets proportional share + remainder
        );

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 28)).unwrap();
        assert_eq!(minutes_on(&summary, date(2026, 12, 27)), MAX_DAILY_MINUTES);
        assert_eq!(minutes_on(&summary, date(2026, 12, 28)), 11);
    }

    #[test]
    fn offline_burst_multi_day_each_day_clamped_to_1440() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 26, 0, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();

        let credited = db
            .record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 28, 0, 0, 0),
                0,
                &[snap(730, "CS2", 4_100)],
            )
            .unwrap();
        assert_eq!(credited, 2_880);

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 28)).unwrap();
        assert_eq!(minutes_on(&summary, date(2026, 12, 26)), MAX_DAILY_MINUTES);
        assert_eq!(minutes_on(&summary, date(2026, 12, 27)), MAX_DAILY_MINUTES);
        assert_eq!(minutes_on(&summary, date(2026, 12, 28)), 0);
    }

    #[test]
    fn multi_game_same_day_total_capped_at_1440() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t0 = utc(2026, 12, 27, 10, 0, 0);
        let t1 = utc(2026, 12, 27, 11, 0, 0);

        // Pass App 200 BEFORE App 100 to verify deterministic app_id ASC cap allocation.
        db.record_playtime_snapshot(
            SID_A,
            t0,
            0,
            &[snap(200, "Game B", 10), snap(100, "Game A", 10)],
        )
        .unwrap();

        let credited = db
            .record_playtime_snapshot(
                SID_A,
                t1,
                0,
                &[snap(200, "Game B", 1_010), snap(100, "Game A", 1_010)],
            )
            .unwrap();
        assert_eq!(credited, MAX_DAILY_MINUTES);

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        let today = &summary.days[13];
        assert_eq!(today.minutes, MAX_DAILY_MINUTES);
        assert_eq!(
            today.top_games,
            vec![("Game A".to_owned(), 1_000), ("Game B".to_owned(), 440)]
        );
    }

    #[test]
    fn adversarial_50_year_gap_and_large_deltas_no_overflow() {
        // 50-year gap with small delta executes in O(1).
        let mut db_small = PulseDb::open_in_memory().unwrap();
        db_small
            .record_playtime_snapshot(SID_A, utc(1976, 1, 1, 0, 0, 0), 0, &[snap(730, "CS2", 10)])
            .unwrap();
        assert_eq!(
            db_small
                .record_playtime_snapshot(
                    SID_A,
                    utc(2026, 12, 27, 12, 0, 0),
                    0,
                    &[snap(730, "CS2", 70)],
                )
                .unwrap(),
            60
        );
        let sum_small = db_small
            .query_last_14_days(SID_A, date(2026, 12, 27))
            .unwrap();
        assert_eq!(minutes_on(&sum_small, date(2026, 12, 27)), 60);

        // 50-year gap with massive delta terminates quickly (bounded O(366)), zero overflow.
        let mut db_large = PulseDb::open_in_memory().unwrap();
        db_large
            .record_playtime_snapshot(SID_A, utc(1976, 1, 1, 0, 0, 0), 0, &[snap(730, "CS2", 10)])
            .unwrap();
        let credited_large = db_large
            .record_playtime_snapshot(
                SID_A,
                utc(2026, 12, 27, 12, 0, 0),
                0,
                &[snap(730, "CS2", 1_000_010)],
            )
            .unwrap();
        assert!(credited_large > 0);
        let sum_large = db_large
            .query_last_14_days(SID_A, date(2026, 12, 27))
            .unwrap();
        assert!(
            sum_large
                .days
                .iter()
                .all(|d| d.minutes <= MAX_DAILY_MINUTES)
        );
    }

    #[test]
    fn multi_account_playtime_and_meta_completely_isolated() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 20, 10, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 20, 11, 0, 0),
            0,
            &[snap(730, "CS2", 145)],
        )
        .unwrap();

        db.record_playtime_snapshot(
            SID_B,
            utc(2026, 12, 26, 10, 0, 0),
            0,
            &[snap(730, "CS2", 500)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_B,
            utc(2026, 12, 26, 10, 30, 0),
            0,
            &[snap(730, "CS2", 525)],
        )
        .unwrap();

        let sum_a = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        let sum_b = db.query_last_14_days(SID_B, date(2026, 12, 27)).unwrap();

        assert_eq!(sum_a.tracked_days_count, 8);
        assert_eq!(minutes_on(&sum_a, date(2026, 12, 20)), 45);
        assert_eq!(minutes_on(&sum_a, date(2026, 12, 26)), 0);

        assert_eq!(sum_b.tracked_days_count, 2);
        assert_eq!(minutes_on(&sum_b, date(2026, 12, 20)), 0);
        assert_eq!(minutes_on(&sum_b, date(2026, 12, 26)), 25);
    }

    #[test]
    fn tracked_days_count_0_1_5_14_and_clamped_at_14() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 10, 8, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();

        assert_eq!(
            db.query_last_14_days(SID_A, date(2026, 12, 9))
                .unwrap()
                .tracked_days_count,
            0
        );
        assert_eq!(
            db.query_last_14_days(SID_A, date(2026, 12, 10))
                .unwrap()
                .tracked_days_count,
            1
        );
        assert_eq!(
            db.query_last_14_days(SID_A, date(2026, 12, 14))
                .unwrap()
                .tracked_days_count,
            5
        );
        assert_eq!(
            db.query_last_14_days(SID_A, date(2026, 12, 23))
                .unwrap()
                .tracked_days_count,
            14
        );
        assert_eq!(
            db.query_last_14_days(SID_A, date(2026, 12, 30))
                .unwrap()
                .tracked_days_count,
            14
        );
    }

    #[test]
    fn query_excludes_days_older_than_13_days_ago() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 13, 10, 0, 0),
            0,
            &[snap(730, "CS2", 100)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 13, 11, 0, 0),
            0,
            &[snap(730, "CS2", 130)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 14, 10, 0, 0),
            0,
            &[snap(730, "CS2", 130)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 14, 11, 0, 0),
            0,
            &[snap(730, "CS2", 170)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 10, 0, 0),
            0,
            &[snap(730, "CS2", 170)],
        )
        .unwrap();
        db.record_playtime_snapshot(
            SID_A,
            utc(2026, 12, 27, 11, 0, 0),
            0,
            &[snap(730, "CS2", 220)],
        )
        .unwrap();

        let summary = db.query_last_14_days(SID_A, date(2026, 12, 27)).unwrap();
        assert_eq!(summary.days.len(), 14);
        assert_eq!(summary.days[0].date, date(2026, 12, 14));
        assert_eq!(summary.days[0].minutes, 40);
        assert_eq!(summary.days[13].date, date(2026, 12, 27));
        assert_eq!(summary.days[13].minutes, 50);
        // Dec 13 is outside the [Dec 14..=Dec 27] window.
        assert!(!summary.days.iter().any(|p| p.date == date(2026, 12, 13)));
    }

    fn seed_day_minutes(db: &mut PulseDb, sid: u64, d: NaiveDate, mins: u32) {
        let steam_id = sid.to_string();
        let date_str = d.format("%Y-%m-%d").to_string();
        db.conn
            .execute(
                "INSERT INTO daily_playtime (steam_id, date_local, app_id, game_name, minutes)
                 VALUES (?1, ?2, 730, 'Counter-Strike 2', ?3)",
                params![steam_id, date_str, mins],
            )
            .unwrap();
    }

    #[test]
    fn analytics_28_day_heatmap_ordering_and_week_over_week_totals() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let today = date(2026, 12, 27);

        // Day outside 28-day window (28 days ago = Nov 29) must not appear in heatmap.
        seed_day_minutes(&mut db, SID_A, today - Days::new(28), 99);
        // Earliest included day (27 days ago = Nov 30).
        seed_day_minutes(&mut db, SID_A, today - Days::new(27), 45);
        // Previous week window: [13..=7] days ago (indices 14..21).
        seed_day_minutes(&mut db, SID_A, today - Days::new(13), 60);
        seed_day_minutes(&mut db, SID_A, today - Days::new(8), 90);
        // This week window: [6..=0] days ago (indices 21..28).
        seed_day_minutes(&mut db, SID_A, today - Days::new(6), 120);
        seed_day_minutes(&mut db, SID_A, today, 30);

        let a = db.query_playtime_analytics(SID_A, today).unwrap();
        assert_eq!(a.daily[30], 30);
        assert_eq!(a.daily[24], 120);
        assert_eq!(a.daily[3], 45);
        assert_eq!(a.daily[2], 99);
        assert!(a.monthly[11] >= 30);
        assert_eq!(a.monthly[10], 144); // Nov 29 (99) + Nov 30 (45)
        assert_eq!(a.heatmap_28_days.len(), 28);
        assert_eq!(a.heatmap_28_days[0].date, today - Days::new(27));
        assert_eq!(a.heatmap_28_days[0].minutes, 45);
        assert_eq!(a.heatmap_28_days[27].date, today);
        assert_eq!(a.heatmap_28_days[27].minutes, 30);
        assert_eq!(a.prev_week_mins, 150);
        assert_eq!(a.this_week_mins, 150);
    }

    #[test]
    fn analytics_rolling_30d_and_12m_survive_new_year_boundary() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let today = date(2027, 1, 1);

        seed_day_minutes(&mut db, SID_A, date(2027, 1, 1), 20);
        seed_day_minutes(&mut db, SID_A, date(2026, 12, 31), 50);
        seed_day_minutes(&mut db, SID_A, date(2026, 12, 2), 15); // 30 days ago -> daily[0]
        seed_day_minutes(&mut db, SID_A, date(2026, 12, 1), 40); // 31 days ago -> excluded from daily
        seed_day_minutes(&mut db, SID_A, date(2026, 2, 15), 80); // 11 months ago -> monthly[0]
        seed_day_minutes(&mut db, SID_A, date(2026, 1, 31), 99); // 12 months ago -> excluded from monthly

        let a = db.query_playtime_analytics(SID_A, today).unwrap();
        assert_eq!(a.daily[30], 20);
        assert_eq!(a.daily[29], 50);
        assert_eq!(a.daily[0], 15);
        assert_eq!(a.daily.iter().sum::<u32>(), 85);

        assert_eq!(a.monthly[11], 20); // 2027-01
        assert_eq!(a.monthly[10], 105); // 2026-12 (50 + 15 + 40)
        assert_eq!(a.monthly[0], 80); // 2026-02
        assert_eq!(a.monthly.iter().sum::<u32>(), 205);
    }

    #[test]
    fn analytics_streak_active_grace_and_broken_with_longest() {
        let today = date(2026, 12, 27);

        // Case 1: Active streak with today played (Dec 25, 26, 27 = 3d), older 5d streak (Dec 10..=14).
        let mut db_active = PulseDb::open_in_memory().unwrap();
        for offset in 13..=17 {
            seed_day_minutes(&mut db_active, SID_A, today - Days::new(offset), 40);
        }
        for offset in 0..=2 {
            seed_day_minutes(&mut db_active, SID_A, today - Days::new(offset), 30);
        }
        let res_active = db_active.query_playtime_analytics(SID_A, today).unwrap();
        assert_eq!(res_active.current_streak_days, 3);
        assert_eq!(res_active.longest_streak_days, 5);

        // Case 2: Yesterday grace (today = 0, yesterday..3d ago played = 3d streak).
        let mut db_grace = PulseDb::open_in_memory().unwrap();
        for offset in 1..=3 {
            seed_day_minutes(&mut db_grace, SID_A, today - Days::new(offset), 25);
        }
        let res_grace = db_grace.query_playtime_analytics(SID_A, today).unwrap();
        assert_eq!(res_grace.current_streak_days, 3);
        assert_eq!(res_grace.longest_streak_days, 3);

        // Case 3: Broken streak on 2-day gap (last active = 2 days ago).
        let mut db_broken = PulseDb::open_in_memory().unwrap();
        for offset in 2..=5 {
            seed_day_minutes(&mut db_broken, SID_A, today - Days::new(offset), 25);
        }
        let res_broken = db_broken.query_playtime_analytics(SID_A, today).unwrap();
        assert_eq!(res_broken.current_streak_days, 0);
        assert_eq!(res_broken.longest_streak_days, 4);
    }

    #[test]
    fn unchanged_snapshot_skips_redundant_update() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let t1 = utc(2026, 12, 27, 10, 0, 0);
        let t2 = utc(2026, 12, 27, 10, 30, 0);
        db.record_playtime_snapshot(SID_A, t1, 0, &[snap(730, "CS2", 120)])
            .unwrap();
        db.record_playtime_snapshot(SID_A, t2, 0, &[snap(730, "CS2", 120)])
            .unwrap();
        let updated_at: i64 = db
            .conn
            .query_row(
                "SELECT updated_at_utc FROM playtime_snapshots WHERE app_id = 730",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(updated_at, t1.timestamp());
        db.shrink_memory().unwrap();
    }
}
