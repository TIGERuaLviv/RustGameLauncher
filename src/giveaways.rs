//! Regional Epic promotions, independent of Steam refreshes and credentials.
use serde_json::Value;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

pub const FREE_GAMES: &str = "https://store.epicgames.com/free-games";

#[derive(Debug, Clone)]
pub struct Giveaway {
    pub title: String,
    pub url: String,
    pub end: i64,
}

fn timestamp(v: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|d| d.timestamp())
}

fn parse(data: &Value, now: i64) -> Option<Vec<Giveaway>> {
    let mut out = Vec::new();
    for game in data
        .pointer("/data/Catalog/searchStore/elements")?
        .as_array()?
    {
        let Some(title) = game["title"]
            .as_str()
            .filter(|t| !t.is_empty() && t.len() < 300 && !t.chars().any(char::is_control))
        else {
            continue;
        };
        if game["price"]["totalPrice"]["discountPrice"].as_u64() != Some(0) {
            continue;
        }
        let Some(groups) = game["promotions"]["promotionalOffers"].as_array() else {
            continue;
        };
        let end = groups
            .iter()
            .filter_map(|g| g["promotionalOffers"].as_array())
            .flatten()
            .filter_map(|offer| {
                let end = timestamp(&offer["endDate"])?;
                (timestamp(&offer["startDate"])? <= now
                    && now < end
                    && offer["discountSetting"]["discountPercentage"].as_u64() == Some(0))
                .then_some(end)
            })
            .max();
        let Some(end) = end else { continue };
        let slug = [
            &game["offerMappings"][0]["pageSlug"],
            &game["catalogNs"]["mappings"][0]["pageSlug"],
            &game["productSlug"],
            &game["urlSlug"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim_end_matches("/home"))
        .find(|s| {
            !s.is_empty()
                && s.len() < 200
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
        let url = slug.map_or_else(
            || FREE_GAMES.to_owned(),
            |s| format!("https://store.epicgames.com/p/{s}"),
        );
        if !out.iter().any(|g: &Giveaway| g.title == title) {
            out.push(Giveaway {
                title: title.to_owned(),
                url,
                end,
            });
        }
    }
    out.sort_by_key(|g| g.end);
    Some(out)
}

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

fn build_fallback_client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .pool_max_idle_per_host(1)
        .pool_idle_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(12))
        .build()
        .ok()
}

async fn read_bounded(response: &mut reqwest::Response, limit: usize) -> Option<Vec<u8>> {
    let initial = response
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map_or(0, |n| n.min(limit));
    let mut bytes = Vec::with_capacity(initial);
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

async fn fetch(client: Option<reqwest::Client>, country: &str) -> Option<Vec<Giveaway>> {
    let cc = country.to_ascii_uppercase();
    let client = match client {
        Some(c) => c,
        None => build_fallback_client()?,
    };
    let mut response = client
        .get("https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions")
        .timeout(Duration::from_secs(12))
        .query(&[
            ("locale", "en-US"),
            ("country", &cc),
            ("allowCountries", &cc),
        ])
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    if response.url().scheme() != "https" {
        return None;
    }
    let bytes = read_bounded(&mut response, MAX_RESPONSE_BYTES).await?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    parse(&json, chrono::Utc::now().timestamp())
}

#[derive(Default)]
pub struct Feed {
    region: Option<&'static str>,
    next: Option<Instant>,
    pending: Option<mpsc::Receiver<Option<Vec<Giveaway>>>>,
}
impl Feed {
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        region: Option<&'static str>,
        games: &mut Vec<Giveaway>,
    ) {
        self.update_on(None, None, ctx, region, games);
    }

    pub fn update_on(
        &mut self,
        runtime: Option<&tokio::runtime::Handle>,
        client: Option<reqwest::Client>,
        ctx: &egui::Context,
        region: Option<&'static str>,
        games: &mut Vec<Giveaway>,
    ) {
        if region != self.region {
            *self = Self {
                region,
                ..Default::default()
            };
            games.clear();
        }
        let Some(cc) = region else { return };
        let now = chrono::Utc::now().timestamp();
        games.retain(|g| g.end > now);
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Some(items)) => {
                    *games = items;
                    let secs = games.first().map_or(1800, |g| (g.end - now).clamp(1, 1800));
                    self.next = Some(Instant::now() + Duration::from_secs(secs as u64));
                }
                Err(mpsc::TryRecvError::Empty) => return,
                _ => self.next = Some(Instant::now() + Duration::from_secs(300)),
            }
            self.pending = None;
        }
        if let Some(next) = self.next.filter(|t| *t > Instant::now()) {
            ctx.request_repaint_after(next.saturating_duration_since(Instant::now()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        if let Some(handle) = runtime {
            handle.spawn(async move {
                let result = fetch(client, cc).await;
                let _ = tx.send(result);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            });
        } else {
            std::thread::spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .ok()
                    .and_then(|rt| rt.block_on(fetch(client, cc)));
                let _ = tx.send(result);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_active_free_offers_and_trusted_links() {
        let mut g = json!({"title":"Demo","productSlug":"demo/home","price":{"totalPrice":{"discountPrice":0}},"promotions":{"promotionalOffers":[{"promotionalOffers":[{"startDate":"2026-01-01T00:00:00Z","endDate":"2026-01-02T00:00:00Z","discountSetting":{"discountPercentage":0}}]}]}});
        let input = |g: &Value| json!({"data":{"Catalog":{"searchStore":{"elements":[g,g]}}}});
        let t = 1767225600;
        let offers = parse(&input(&g), t).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].url, "https://store.epicgames.com/p/demo");
        assert!(parse(&input(&g), t - 1).unwrap().is_empty());
        assert!(parse(&input(&g), t + 86400).unwrap().is_empty());
        g["productSlug"] = json!("//example.org");
        assert_eq!(parse(&input(&g), t).unwrap()[0].url, FREE_GAMES);
        g["price"]["totalPrice"]["discountPrice"] = json!(100);
        assert!(parse(&input(&g), t).unwrap().is_empty());
    }
    #[tokio::test]
    async fn oversized_response_is_rejected() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 2048]))
            .mount(&server)
            .await;
        let mut resp = reqwest::get(server.uri()).await.unwrap();
        assert!(read_bounded(&mut resp, 1024).await.is_none());
        let mut resp_ok = reqwest::get(server.uri()).await.unwrap();
        assert_eq!(read_bounded(&mut resp_ok, 2048).await.unwrap().len(), 2048);
    }
    #[tokio::test]
    #[ignore = "live regional catalog"]
    async fn live_ua() {
        let offers = fetch(None, "ua").await.expect("Epic response");
        println!("Active offers: {}", offers.len());
        for item in offers {
            println!("{} {}", item.title, item.url);
        }
    }
}
