//! Semantic icons mapped to SVGs converted verbatim from the X 12.46.1 APK
//! vector drawables (see assets/icons/MANIFEST.md).
//!
//! The enum, `asset()` and `svg_data()` are all generated from the single
//! `icons!` table below so the three can never drift apart.

#![expect(
    dead_code,
    reason = "icon catalogue mirroring the APK asset set; adopted incrementally by pages"
)]

/// Single source of truth for the icon enum and its assets.
///
/// Each row is `Variant => "file-stem"` under `assets/icons/`. The macro
/// generates the `Icon` enum, `Icon::asset` and `svg_data` (embedded via
/// `include_str!`).
macro_rules! icons {
    ( $( $variant:ident => $file:literal ),+ $(,)? ) => {
        /// Semantic icon names used by the UI. Each variant maps to an SVG
        /// converted verbatim from the X 12.46.1 APK vector drawables.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Icon {
            $( $variant ),+
        }

        impl Icon {
            /// Path relative to the assets directory.
            pub fn asset(self) -> &'static str {
                match self {
                    $( Icon::$variant => concat!("icons/", $file, ".svg") ),+
                }
            }
        }

        /// Return the embedded SVG source for an icon.
        pub fn svg_data(icon: Icon) -> &'static str {
            match icon {
                $(
                    Icon::$variant => include_str!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/assets/icons/",
                        $file,
                        ".svg"
                    ))
                ),+
            }
        }
    };
}

icons! {
    // Navigation.
    Home => "nav-home-outline",
    HomeFilled => "nav-home-filled",
    Search => "nav-search-outline",
    SearchFilled => "nav-search-filled",
    Communities => "nav-communities-outline",
    CommunitiesFilled => "nav-communities-filled",
    Notifications => "nav-notifications-outline",
    NotificationsFilled => "nav-notifications-filled",
    Messages => "nav-messages-outline",
    MessagesFilled => "nav-messages-filled",
    Grok => "nav-grok",
    GrokFilled => "nav-grok-filled",
    Bookmarks => "nav-bookmarks-outline",
    BookmarksFilled => "nav-bookmarks-filled",
    Lists => "nav-lists-outline",
    ListsFilled => "nav-lists-filled",
    Profile => "nav-profile-outline",
    ProfileFilled => "nav-profile-filled",
    More => "nav-more-horizontal",
    // The leading glyph of every row in x-web's trend ⋯ menu (live DOM, r28:
    // one icon, a face in a circled outline, on all six rows).
    TrendFeedback => "misc-trend-feedback",
    // The circular arrow x-web puts before "Retry" in a failed timeline's pill
    // (live DOM, r29: 20px glyph, four px before the label).
    Restart => "misc-restart",
    MoreCircle => "nav-more-circle",
    Settings => "nav-settings-outline",
    Compose => "nav-compose-filled",
    // x-web's Nov-2026 primary navigation (dom/home.html), drawn from the live
    // nav glyphs rather than the APK drawables.
    FollowPlus => "nav-follow",
    Calls => "nav-calls",
    Premium => "nav-premium",
    History => "nav-history",
    Plus => "compose-plus",
    GrokBot => "brand-grok-bot",
    GrokBotDisc => "grok-bot-disc",
    GrokBotEyes => "grok-bot-eyes",
    Watermark => "misc-grid",
    Gift => "promo-gift",

    // Post actions.
    Reply => "action-reply-outline",
    ReplyFilled => "action-reply-filled",
    Repost => "action-repost-outline",
    RepostFilled => "action-repost-filled",
    Like => "action-like-outline",
    LikeFilled => "action-like-filled",
    Views => "action-views-filled",
    Share => "action-share-outline",
    ShareFilled => "action-share-filled",
    BookmarkAdd => "action-bookmark-add",
    BookmarkRemove => "action-bookmark-remove",
    Quote => "action-quote",
    // x-web's paper-plane glyph on the share menu's "Send via Chat" row.
    Send => "action-send-outline",
    Pin => "action-pin-outline",
    // The `</>` glyph x-web puts before the post menu's "Embed" row.
    Code => "misc-code",

    // Compose and common.
    Photo => "compose-photo-outline",
    Gif => "compose-gif",
    GifPill => "compose-gif-pill-outline",
    Emoji => "compose-emoji-outline",
    Schedule => "compose-schedule",
    Location => "compose-location-outline",
    Poll => "compose-poll-outline",
    Camera => "compose-camera-outline",
    VideoCamera => "media-video-camera-outline",
    Trash => "compose-trash-outline",
    Flag => "compose-flag",
    Sun => "misc-sun",
    Close => "misc-close",
    ArrowUp => "misc-arrow-up",
    PillArrowUp => "misc-arrow-up-pill",
    XChat => "brand-xchat-outline",
    ArrowLeft => "misc-arrow-left",
    ArrowRight => "misc-arrow-right",
    ArrowUpRight => "misc-arrow-up-right",
    ChevronDown => "misc-chevron-down",
    ChevronUp => "misc-chevron-up",
    Keyboard => "misc-keyboard",
    ChevronRight => "misc-chevron-right",
    ChevronLeft => "misc-chevron-left",
    // The profile meta row's glyphs, taken from the x-web DOM: the chain link
    // beside the website, the pin before the location and the calendar before
    // the join date. The checkmark is the pricing list's bullet.
    Link => "misc-link",
    LocationPin => "misc-location",
    Calendar => "misc-calendar",
    // The briefcase before a professional account's category.
    Briefcase => "misc-briefcase",
    // The mask before a parody/commentary/fan account's label.
    FanLabel => "misc-fan-label",
    // The balloon before an account's birth date.
    Balloon => "misc-balloon",
    // The edit-profile overlay controls: add a photo, edit it, remove it.
    CameraPlus => "compose-camera-plus",
    ImageEdit => "misc-image-edit",
    Check => "verify-checkmark",
    Recent => "misc-history",
    Globe => "misc-globe-outline",
    Sparkle => "misc-sparkle-outline",
    VerifiedBlue => "verify-badge-blue",
    VerifiedGold => "verify-badge-gold",
    BrandX => "brand-x",

    // Window controls for the client-side titlebar.
    WindowMinimize => "misc-window-minimize",
    WindowMaximize => "misc-window-maximize",
    WindowRestore => "misc-window-restore",
    WindowClose => "misc-window-close",

    // Added by the components kit.
    Person => "nav-account",
    Follow => "action-follow-filled",
    Play => "media-play-filled",
    PictureInPicture => "media-pip",
    Captions => "media-captions",
    Fullscreen => "media-fullscreen",
    MediaPause => "media-pause-filled",
    MediaSound => "media-sound",
    MediaSoundOff => "media-sound-off",
    ComposeFeather => "nav-compose-feather",
    ComposeDm => "nav-compose-dm",
    VerifiedGovernment => "verify-badge-government",
    Lock => "misc-lock-outline",

    // Page affordances (settings rows, the lists header, Grok's chips).
    BarChart => "action-views-horizontal",
    Help => "misc-help",
    ArrowDown => "misc-arrow-down",
    Info => "misc-info",
    // x-web draws a circle with a slash for Block; the icon set has no slash
    // glyph, so the close-circle stands in (GAPS notes the substitution).
    Block => "misc-close-circle-outline",
    Filter => "misc-filter",
    // Settings pane glyphs, matched to x-web's rows (assets from the APK set).
    People => "nav-communities-outline",
    Pencil => "compose-pencil-outline",
    Topics => "misc-topics",
    Mute => "media-sound-off",
    ChatBubble => "nav-messages-outline",
    Mic => "media-mic-outline",
    Contacts => "nav-profile-outline",
    Sliders => "nav-settings-sliders",
    Book => "misc-book",
    Hash => "misc-hash",
    Star => "misc-star-outline",
    MediaStack => "misc-media-stack",
    Inbox => "misc-inbox",
}

/// Build a GPUI SVG element. GPUI rasterises SVGs as an alpha mask tinted by
/// `text_color`, so the colour is applied via styling rather than by editing
/// the SVG.
pub fn icon_el(icon: Icon, color: gpui::Rgba, size: gpui::Pixels) -> gpui::Svg {
    use gpui::{Styled as _, svg};
    svg()
        .data(svg_data(icon).as_bytes())
        .size(size)
        .flex_none()
        .text_color(color)
}
