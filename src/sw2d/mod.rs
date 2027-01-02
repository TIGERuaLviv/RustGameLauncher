//! Opt-in zero-GPU software-2D backend (`--renderer sw2d` / `STEAM_PULSE_RENDERER=sw2d`).
//!
//! Glow remains the default renderer unless explicitly opted into `sw2d`. On Windows, if the
//! layered Win32 host fails to initialize, `main.rs` falls back cleanly to Glow.

pub mod raster;
#[cfg(windows)]
pub mod win_host;

/// Selected rendering backend for the desktop widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RendererBackend {
    /// Default `eframe` / `egui_glow` OpenGL renderer.
    #[default]
    Glow,
    /// Opt-in zero-GPU software-2D rasterizer (`CreateDIBSection` + `UpdateLayeredWindow`).
    Sw2d,
}

impl RendererBackend {
    /// Parses a renderer backend name (case-insensitive `"glow"` or `"sw2d"`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "glow" => Ok(Self::Glow),
            "sw2d" => Ok(Self::Sw2d),
            other => Err(format!(
                "invalid renderer backend '{other}' (expected 'glow' or 'sw2d')"
            )),
        }
    }

    /// Resolves the backend with CLI flag precedence over `STEAM_PULSE_RENDERER`, defaulting to `Glow`.
    pub fn resolve(cli_flag: Option<&str>, env_val: Option<&str>) -> Result<Self, String> {
        if let Some(cli) = cli_flag {
            return Self::parse(cli);
        }
        if let Some(env) = env_val.map(str::trim).filter(|s| !s.is_empty()) {
            return Self::parse(env);
        }
        Ok(Self::Glow)
    }

    /// Returns the canonical lowercase CLI name for this backend.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Glow => "glow",
            Self::Sw2d => "sw2d",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RendererBackend;

    #[test]
    fn parse_accepts_glow_and_sw2d_case_insensitively() {
        assert_eq!(RendererBackend::parse("glow").unwrap(), RendererBackend::Glow);
        assert_eq!(RendererBackend::parse("GLOW").unwrap(), RendererBackend::Glow);
        assert_eq!(RendererBackend::parse(" sw2d ").unwrap(), RendererBackend::Sw2d);
        assert_eq!(RendererBackend::parse("SW2D").unwrap(), RendererBackend::Sw2d);
        assert!(RendererBackend::parse("vulkan").is_err());
        assert!(RendererBackend::parse("").is_err());
    }

    #[test]
    fn resolve_prefers_cli_over_env_and_defaults_to_glow() {
        assert_eq!(RendererBackend::resolve(None, None).unwrap(), RendererBackend::Glow);
        assert_eq!(
            RendererBackend::resolve(None, Some("   ")).unwrap(),
            RendererBackend::Glow
        );
        assert_eq!(
            RendererBackend::resolve(None, Some("sw2d")).unwrap(),
            RendererBackend::Sw2d
        );
        assert_eq!(
            RendererBackend::resolve(Some("glow"), Some("sw2d")).unwrap(),
            RendererBackend::Glow
        );
        assert_eq!(
            RendererBackend::resolve(Some("sw2d"), Some("glow")).unwrap(),
            RendererBackend::Sw2d
        );
        assert!(RendererBackend::resolve(Some("invalid"), Some("sw2d")).is_err());
        assert!(RendererBackend::resolve(None, Some("invalid")).is_err());
    }
}
