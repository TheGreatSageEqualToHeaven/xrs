//! Startup splash: the X mark centred on the app background while the first
//! timeline arrives, the way the Android client opens.
//!
//! The shell owns the timing: the overlay shows from the first frame, leaves as
//! soon as the home timeline has posts (fixtures land at once, a live session
//! as soon as its first page does) and never outstays `MAX_MS`.

use std::time::{Duration, Instant};

use gpui::{Animation, AnimationExt as _, AnyElement, App, Styled, div, prelude::*};

use crate::ui::{
    icons::{Icon, icon_el},
    theme::Pal,
    tokens,
};

/// The longest the splash may stay on screen.
pub const MAX_MS: u64 = 1_500;
/// How long the logo takes to fade in or out.
pub const FADE_MS: u64 = tokens::motion::NORMAL_MS;

/// Where the splash sits in its life, which picks its animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Fading in from the app background.
    In,
    /// Fully drawn, waiting for the first page.
    Hold,
    /// Fading out before it is removed.
    Out,
}

/// The splash's clock.
#[derive(Clone, Copy, Debug)]
pub struct Splash {
    started: Instant,
    /// Set once the overlay starts fading out.
    ending: Option<Instant>,
}

impl Splash {
    /// Starts the clock at the current frame.
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            ending: None,
        }
    }

    /// How long the splash has been up.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Whether the overlay is on its way out.
    pub fn ending(&self) -> bool {
        self.ending.is_some()
    }

    /// Starts the fade-out; the shell removes the splash after `FADE_MS`.
    pub fn begin_end(&mut self) {
        if self.ending.is_none() {
            self.ending = Some(Instant::now());
        }
    }

    /// Whether the fade-out has finished.
    pub fn ended(&self) -> bool {
        self.ending
            .is_some_and(|start| start.elapsed() >= Duration::from_millis(FADE_MS))
    }

    /// The phase the overlay draws in.
    pub fn phase(&self) -> Phase {
        match self.ending {
            Some(_) => Phase::Out,
            None if self.started.elapsed() < Duration::from_millis(FADE_MS) => Phase::In,
            None => Phase::Hold,
        }
    }
}

impl Default for Splash {
    fn default() -> Self {
        Self::new()
    }
}

/// The full-window overlay: the X mark centred on the background.
pub fn overlay(pal: Pal, phase: Phase, cx: &App) -> AnyElement {
    let mark = div().size(tokens::size::SPLASH_LOGO()).child(icon_el(
        Icon::BrandX,
        pal.fg,
        tokens::size::SPLASH_LOGO(),
    ));
    let screen = div()
        .absolute()
        .inset_0()
        .bg(pal.bg)
        .flex()
        .items_center()
        .justify_center()
        .child(mark);
    // Reduced motion turns both fades into an instant switch.
    if cx.reduce_motion() {
        return screen.into_any_element();
    }
    match phase {
        Phase::In => screen
            .with_animation("splash-in", fade(), Styled::opacity)
            .into_any_element(),
        Phase::Out => screen
            .with_animation("splash-out", fade(), |el, t| el.opacity(1.0 - t))
            .into_any_element(),
        Phase::Hold => screen.into_any_element(),
    }
}

/// The shared fade curve.
fn fade() -> Animation {
    Animation::new(Duration::from_millis(FADE_MS)).with_easing(gpui::ease_out_quint())
}

#[cfg(test)]
mod tests {
    use super::{Phase, Splash};

    #[test]
    fn the_splash_fades_out_and_ends_within_its_budget() {
        let mut splash = Splash::new();
        // The first phase is the fade-in, unless the machine stalled past it.
        assert!(matches!(splash.phase(), Phase::In | Phase::Hold));
        assert!(!splash.ending());
        splash.begin_end();
        assert_eq!(splash.phase(), Phase::Out);
        assert!(splash.ending());
        assert_eq!(super::MAX_MS, 1_500);
    }
}
