use rune::{Color, Shape, canvas};

pub static EMC2_MARK: rune::Icon = rune::Icon::svg(
    "emc2-mark",
    r#"<svg viewBox="0 0 100 100" fill="currentColor"><path d="M98.71 23A32 32 0 0 0 68 0H0V67H20C21.73 66.89 23.57 66.75 25.2 66.31C26.82 65.88 28.27 65.23 29.74 64.4C31.2 63.57 32.59 62.54 33.97 61.35C35.35 60.16 36.7 58.77 38.04 57.28C39.37 55.79 40.68 54.12 42 52.41C43.32 50.71 44.61 48.88 45.96 47.06C47.3 45.24 48.63 43.34 50.05 41.52C51.47 39.69 52.91 37.83 54.48 36.09C56.05 34.35 57.67 32.63 59.47 31.1C61.27 29.57 63.18 28.1 65.29 26.92C67.4 25.75 69.69 24.7 72.14 24.05C74.59 23.39 77.38 23.17 80 23H98.71Z"/><path d="M1.29 77A32 32 0 0 0 32 100H100V33H80C78.27 33.11 76.43 33.25 74.8 33.69C73.18 34.12 71.73 34.77 70.26 35.6C68.8 36.43 67.41 37.46 66.03 38.65C64.65 39.84 63.3 41.23 61.96 42.72C60.63 44.21 59.32 45.88 58 47.59C56.68 49.29 55.39 51.12 54.04 52.94C52.7 54.76 51.37 56.66 49.95 58.48C48.53 60.31 47.09 62.17 45.52 63.91C43.95 65.65 42.33 67.37 40.53 68.9C38.73 70.43 36.82 71.9 34.71 73.08C32.6 74.25 30.31 75.3 27.86 75.95C25.41 76.61 22.62 76.83 20 77H1.29Z"/></svg>"#,
);

macro_rules! stroke_icon {
    ($name:ident, $slug:literal, $body:literal) => {
        pub static $name: rune::Icon = rune::Icon {
            name: $slug,
            view: 24.0,
            body: concat!(
                "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
                $body,
                "</g>"
            ),
        };
    };
}

stroke_icon!(
    TODAY,
    "emc2-today",
    r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/>"#
);
stroke_icon!(
    PROJECTS,
    "emc2-projects",
    r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z"/><path d="M8 13h8M8 17h5"/>"#
);
stroke_icon!(
    CALENDAR,
    "emc2-calendar",
    r#"<rect x="3" y="4" width="18" height="17" rx="2"/><path d="M16 2v4M8 2v4M3 10h18"/>"#
);
stroke_icon!(
    AGENT,
    "emc2-agent",
    r#"<rect x="5" y="8" width="14" height="11" rx="3"/><path d="M12 8V4M8 4h8"/><circle cx="9" cy="13" r="0.8" fill="currentColor" stroke="none"/><circle cx="15" cy="13" r="0.8" fill="currentColor" stroke="none"/><path d="M9 16h6"/>"#
);
stroke_icon!(
    CONTACTS,
    "emc2-contacts",
    r#"<path d="M16 21v-2a4 4 0 0 0-4-4H7a4 4 0 0 0-4 4v2"/><circle cx="9.5" cy="8" r="4"/><path d="M21 21v-2a4 4 0 0 0-3-3.87M15.5 4.13a4 4 0 0 1 0 7.75"/>"#
);
stroke_icon!(
    MAIL,
    "emc2-mail",
    r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m3 6 9 7 9-7"/>"#
);
stroke_icon!(
    MAIL_STACK,
    "emc2-mail-stack",
    r#"<path d="M6 3h12M4 6h16"/><rect x="2" y="9" width="20" height="12" rx="2"/><path d="m2 10 10 6 10-6"/>"#
);
stroke_icon!(
    INBOX,
    "emc2-inbox",
    r#"<path d="M22 12h-6l-2 3h-4l-2-3H2"/><path d="M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>"#
);
stroke_icon!(
    SENT,
    "emc2-sent",
    r#"<path d="M22 2L11 13"/><path d="M22 2l-7 20-4-9-9-4 20-7z"/>"#
);
stroke_icon!(
    DRAFTS,
    "emc2-drafts",
    r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/><path d="M8 15l5.5-5.5a1.4 1.4 0 0 1 2 2L10 17l-3 1 1-3z"/>"#
);
stroke_icon!(
    SCHEDULED,
    "emc2-scheduled",
    r#"<rect x="3" y="4" width="18" height="17" rx="2"/><path d="M16 2v4M8 2v4M3 10h18"/><path d="M12 13v3l2 2"/>"#
);
stroke_icon!(
    SNOOZED,
    "emc2-snoozed",
    r#"<circle cx="12" cy="13" r="8"/><path d="M12 9v4l2.5 2.5"/><path d="M15 3h5l-5 5h5"/>"#
);
stroke_icon!(
    HANDLED,
    "emc2-handled",
    r#"<circle cx="12" cy="12" r="10"/><path d="M8 12.5l2.5 2.5L16 9.5"/>"#
);
stroke_icon!(
    ARCHIVE,
    "emc2-archive",
    r#"<rect x="3" y="4" width="18" height="5" rx="1"/><path d="M5 9v9a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9"/><path d="M10 13h4"/>"#
);
stroke_icon!(
    ALL_MAIL,
    "emc2-all-mail",
    r#"<rect x="3" y="6" width="18" height="13" rx="2"/><path d="M3 8l9 6 9-6"/><path d="M7 3h10"/>"#
);
stroke_icon!(
    TRASH,
    "emc2-trash",
    r#"<path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6M14 11v6"/>"#
);
stroke_icon!(
    SETTINGS,
    "emc2-settings",
    r#"<path d="m9 3-.6 2.4-2.1 1.2L4 6 2 9l1.8 1.8v2.4L2 15l2 3 2.3-.6 2.1 1.2L9 21h6l.6-2.4 2.1-1.2L20 18l2-3-1.8-1.8v-2.4L22 9l-2-3-2.3.6-2.1-1.2L15 3Z"/><circle cx="12" cy="12" r="3"/>"#
);
stroke_icon!(
    SIDEBAR_TOGGLE,
    "emc2-sidebar-toggle",
    r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/>"#
);

stroke_icon!(
    TAB_PRIMARY,
    "emc2-tab-primary",
    r#"<path d="M4 6h16v12H4z"/><path d="M4 8l8 5 8-5"/><path d="M12 3l1.2 2.4 2.4.2-1.8 1.7.5 2.4-2.3-1.2-2.3 1.2.5-2.4-1.8-1.7 2.4-.2L12 3z"/>"#
);
stroke_icon!(
    TAB_SOCIAL,
    "emc2-tab-social",
    r#"<path d="M17 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9.5" cy="8" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87M16 4.13a4 4 0 0 1 0 7.75"/>"#
);
stroke_icon!(
    TAB_PROMOTIONS,
    "emc2-tab-promotions",
    r#"<path d="M20.59 13.41L11 3H4v7l9.59 10.41a2 2 0 0 0 2.82 0l4.18-4.18a2 2 0 0 0 0-2.82z"/><circle cx="7.5" cy="6.5" r="0.8" fill="currentColor" stroke="none"/>"#
);
stroke_icon!(
    TAB_NEWSLETTERS,
    "emc2-tab-newsletters",
    r#"<path d="M4 22h16a2 2 0 0 0 2-2V4a2 2 0 0 0-2-2H8a2 2 0 0 0-2 2v16a2 2 0 0 1-4 0V9"/><path d="M18 14h-8M15 18h-5M10 6h8v4h-8z"/>"#
);
stroke_icon!(
    TAB_TRANSACTIONS,
    "emc2-tab-transactions",
    r#"<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M2 10h20"/><path d="M6 15h4"/>"#
);
stroke_icon!(
    TAB_UPDATES,
    "emc2-tab-updates",
    r#"<path d="M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>"#
);

stroke_icon!(
    COMPOSE,
    "emc2-compose",
    r#"<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"/>"#
);
stroke_icon!(
    SEARCH,
    "emc2-search",
    r#"<circle cx="11" cy="11" r="8"/><path d="M21 21l-4.35-4.35"/>"#
);
stroke_icon!(
    COMMANDS,
    "emc2-commands",
    r#"<path d="M18 3a3 3 0 0 0-3 3v12a3 3 0 0 0 3-3H6a3 3 0 0 0 3 3V6a3 3 0 0 0-3 3h12a3 3 0 0 0 0-6z"/>"#
);
stroke_icon!(
    SYNC,
    "emc2-sync",
    r#"<polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/>"#
);
stroke_icon!(
    IMAGES,
    "emc2-images",
    r#"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="M21 15l-5-5L5 21"/>"#
);
stroke_icon!(
    IMAGES_OFF,
    "emc2-images-off",
    r#"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="M21 15l-5-5L5 21"/><path d="M3 3l18 18"/>"#
);
stroke_icon!(
    PRIVACY,
    "emc2-privacy",
    r#"<path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/>"#
);
stroke_icon!(
    PRIVACY_OFF,
    "emc2-privacy-off",
    r#"<path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94"/><path d="M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19"/><path d="M14.12 14.12a3 3 0 1 1-4.24-4.24"/><path d="M1 1l22 22"/>"#
);
stroke_icon!(
    REPLY,
    "emc2-reply",
    r#"<polyline points="9 17 4 12 9 7"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/>"#
);
stroke_icon!(
    REPLY_ALL,
    "emc2-reply-all",
    r#"<polyline points="7 17 2 12 7 7"/><polyline points="12 17 7 12 12 7"/><path d="M22 18v-2a4 4 0 0 0-4-4H7"/>"#
);
stroke_icon!(
    FORWARD,
    "emc2-forward",
    r#"<polyline points="15 17 20 12 15 7"/><path d="M4 18v-2a4 4 0 0 1 4-4h12"/>"#
);
stroke_icon!(
    STAR,
    "emc2-star",
    r#"<path d="m12 2 3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01Z"/>"#
);
pub static STAR_ACTIVE: rune::Icon = rune::Icon::svg(
    "emc2-star-active",
    r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="m12 2 3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01Z"/></svg>"#,
);
stroke_icon!(
    PIN,
    "emc2-pin",
    r#"<path d="m16 3 5 5-4 1-3 6-2-2-5 5-1-1 5-5-2-2 6-3Z"/>"#
);
stroke_icon!(
    ARROW_LEFT,
    "emc2-arrow-left",
    r#"<path d="M20 12H4m6-6-6 6 6 6"/>"#
);
stroke_icon!(
    TASK_SQUARE,
    "emc2-task-square",
    r#"<rect x="4" y="4" width="16" height="16" rx="2.5"/><path d="m8.5 12.5 2.5 2.5L16 9.5"/>"#
);
stroke_icon!(
    SUN,
    "emc2-sun",
    r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M2 12h2m16 0h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#
);
stroke_icon!(
    UNREAD,
    "emc2-unread",
    r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 7l9 6 9-6"/><circle cx="18" cy="6" r="3" fill="currentColor" stroke="none"/>"#
);
stroke_icon!(
    TEACH,
    "emc2-teach",
    r#"<path d="M22 10L12 5 2 10l10 5 10-5z"/><path d="M6 12v5c3 3 9 3 12 0v-5"/><path d="M22 10v6"/>"#
);
stroke_icon!(
    MORE,
    "emc2-more",
    r#"<circle cx="5" cy="12" r="1" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1" fill="currentColor" stroke="none"/>"#
);
stroke_icon!(
    SEND,
    "emc2-send",
    r#"<path d="M22 2L11 13"/><path d="M22 2l-7 20-4-9-9-4 20-7z"/>"#
);
stroke_icon!(
    CLOCK,
    "emc2-clock",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>"#
);
stroke_icon!(
    ATTACH,
    "emc2-attach",
    r#"<path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.49 8.49a2 2 0 0 1-2.83-2.83l8.49-8.48"/>"#
);
pub static IMPORTANT: rune::Icon = rune::Icon::svg(
    "emc2-important",
    r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M3 5h12l5 7-5 7H3l4-7z"/></svg>"#,
);

stroke_icon!(CHECK, "emc2-check", r#"<path d="M20 6L9 17l-5-5"/>"#);
stroke_icon!(MINUS, "emc2-minus", r#"<path d="M5 12h14"/>"#);
stroke_icon!(CLOSE, "emc2-close", r#"<path d="M18 6L6 18M6 6l12 12"/>"#);
stroke_icon!(PLUS, "emc2-plus", r#"<path d="M12 5v14M5 12h14"/>"#);
stroke_icon!(
    CHEVRON_LEFT,
    "emc2-chevron-left",
    r#"<polyline points="15 18 9 12 15 6"/>"#
);
stroke_icon!(
    CHEVRON_RIGHT,
    "emc2-chevron-right",
    r#"<polyline points="9 18 15 12 9 6"/>"#
);
stroke_icon!(
    CHEVRON_DOWN,
    "emc2-chevron-down",
    r#"<polyline points="6 9 12 15 18 9"/>"#
);
stroke_icon!(
    CHEVRON_UP,
    "emc2-chevron-up",
    r#"<polyline points="6 15 12 9 18 15"/>"#
);
stroke_icon!(
    FILTER,
    "emc2-filter",
    r#"<polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"/>"#
);
stroke_icon!(
    SPARKLES,
    "emc2-sparkles",
    r#"<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z"/><path d="M19 3l.8 2.2L22 6l-2.2.8L19 9l-.8-2.2L16 6l2.2-.8L19 3z"/><path d="M5 15l.8 2.2L8 18l-2.2.8L5 21l-.8-2.2L2 18l2.2-.8L5 15z"/>"#
);
stroke_icon!(
    SHIELD,
    "emc2-shield",
    r#"<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>"#
);
stroke_icon!(
    KEY,
    "emc2-key",
    r#"<circle cx="7.5" cy="15.5" r="4.5"/><path d="M10.8 12.2L21 2M15 8l3 3M18 5l3 3"/>"#
);
stroke_icon!(
    DOWNLOAD,
    "emc2-download",
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><path d="M12 15V3"/>"#
);
stroke_icon!(
    UPLOAD,
    "emc2-upload",
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><path d="M12 3v12"/>"#
);
stroke_icon!(
    EXTERNAL_LINK,
    "emc2-external-link",
    r#"<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><path d="M10 14L21 3"/>"#
);
stroke_icon!(
    KEYBOARD,
    "emc2-keyboard",
    r#"<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M10 13h.01M14 13h.01M18 13h.01M8 17h8"/>"#
);

const LOCKUP_MARK_TOP_PATH: &str = "M 81.534 18.998 A 26.432 26.432 0 0 0 56.168 0 H 0 V 55.342 H 16.52 C 17.949 55.251 19.469 55.136 20.815 54.772 C 22.153 54.417 23.351 53.88 24.565 53.194 C 25.771 52.509 26.919 51.658 28.059 50.675 C 29.199 49.692 30.314 48.544 31.421 47.313 C 32.52 46.083 33.602 44.703 34.692 43.291 C 35.782 41.886 36.848 40.375 37.963 38.872 C 39.07 37.368 40.168 35.799 41.341 34.296 C 42.514 32.784 43.704 31.248 45 29.81 C 46.297 28.373 47.635 26.952 49.122 25.689 C 50.609 24.425 52.187 23.211 53.93 22.236 C 55.672 21.269 57.564 20.402 59.588 19.865 C 61.611 19.32 63.916 19.138 66.08 18.998 H 81.534 Z";
const LOCKUP_MARK_BOTTOM_PATH: &str = "M 1.066 63.602 A 26.432 26.432 0 0 0 26.432 82.6 H 82.6 V 27.258 H 66.08 C 64.651 27.349 63.131 27.464 61.785 27.828 C 60.447 28.183 59.249 28.72 58.035 29.406 C 56.829 30.091 55.681 30.942 54.541 31.925 C 53.401 32.908 52.286 34.056 51.179 35.287 C 50.08 36.517 48.998 37.897 47.908 39.309 C 46.818 40.714 45.752 42.225 44.637 43.728 C 43.53 45.232 42.432 46.801 41.259 48.304 C 40.086 49.816 38.896 51.352 37.6 52.79 C 36.303 54.227 34.965 55.648 33.478 56.911 C 31.991 58.175 30.413 59.389 28.67 60.364 C 26.928 61.33 25.036 62.198 23.012 62.735 C 20.989 63.28 18.684 63.462 16.52 63.602 H 1.066 Z";
const LOCKUP_WORDMARK_PATH: &str = "M 151.98 76.3 L 107.38 76.3 L 107.38 6.3 L 151.98 6.3 L 151.98 15.2 L 118.38 15.2 L 118.38 36.5 L 148.98 36.5 L 148.98 45.3 L 118.38 45.3 L 118.38 67.4 L 151.98 67.4 L 151.98 76.3 Z M 167.28 76.3 L 156.28 76.3 L 156.28 26.7 L 167.28 26.7 L 167.28 33.2 Q 169.68 29.6 173.58 27.5 Q 177.58 25.5 182.48 25.5 L 182.48 25.5 Q 188.28 25.5 192.48 27.8 Q 196.58 30.1 198.88 34.7 L 198.88 34.7 Q 201.58 30.4 206.08 27.9 Q 210.68 25.5 216.08 25.5 L 216.08 25.5 Q 225.38 25.5 230.58 31.2 Q 235.88 36.8 235.88 47.9 L 235.88 47.9 L 235.88 76.3 L 224.98 76.3 L 224.98 49 Q 224.98 42 222.28 38.4 Q 219.48 34.9 214.08 34.9 L 214.08 34.9 Q 208.58 34.9 205.08 39 Q 201.68 43.1 201.68 50.7 L 201.68 50.7 L 201.68 76.3 L 190.68 76.3 L 190.68 49 Q 190.68 42 187.88 38.4 Q 185.08 34.9 179.68 34.9 L 179.68 34.9 Q 174.28 34.9 170.78 39 Q 167.28 43.1 167.28 50.7 L 167.28 50.7 L 167.28 76.3 Z M 264.68 77.5 L 264.68 77.5 Q 257.28 77.5 251.58 74.2 Q 245.78 70.9 242.48 65 Q 239.18 59.2 239.18 51.5 L 239.18 51.5 Q 239.18 43.8 242.48 37.9 Q 245.78 32.1 251.58 28.8 Q 257.28 25.5 264.68 25.5 L 264.68 25.5 Q 273.88 25.5 280.18 30.3 Q 286.48 35.1 288.18 43.4 L 288.18 43.4 L 276.78 43.4 Q 275.78 39.4 272.48 37.2 Q 269.18 34.9 264.58 34.9 L 264.58 34.9 Q 260.88 34.9 257.58 36.8 Q 254.38 38.8 252.48 42.4 Q 250.48 46.1 250.48 51.5 L 250.48 51.5 Q 250.48 56.8 252.48 60.5 Q 254.38 64.3 257.58 66.2 Q 260.88 68.1 264.58 68.1 L 264.58 68.1 Q 269.18 68.1 272.48 65.9 Q 275.78 63.7 276.78 59.6 L 276.78 59.6 L 288.18 59.6 Q 286.58 67.6 280.18 72.5 Q 273.88 77.5 264.68 77.5 Z M 323.18 47.6 L 293.38 47.6 L 293.38 44.5 Q 293.38 39.5 294.88 36.3 Q 296.28 33 299.08 30.9 Q 301.78 28.9 305.68 27.1 L 305.68 27.1 L 307.38 26.4 Q 311.08 24.7 313.28 23 Q 315.38 21.4 315.38 18.6 L 315.38 18.6 Q 315.38 17.1 314.68 15.7 Q 313.98 14.4 312.48 13.5 Q 310.98 12.7 308.58 12.7 L 308.58 12.7 Q 306.18 12.7 304.48 13.6 Q 302.88 14.6 301.98 16.2 Q 301.08 17.7 301.08 19.8 L 301.08 19.8 L 293.88 19.8 Q 293.88 15.2 295.98 12.2 Q 297.98 9.3 301.38 7.8 Q 304.78 6.3 308.88 6.3 L 308.88 6.3 Q 313.28 6.3 316.38 7.8 Q 319.38 9.4 321.08 12.1 Q 322.68 14.8 322.68 18.2 L 322.68 18.2 Q 322.68 22.3 320.08 25.6 Q 317.38 29 311.28 31.9 L 311.28 31.9 L 308.38 33.3 Q 305.68 34.5 304.08 35.8 Q 302.58 37.1 301.88 38.5 Q 301.28 39.8 301.28 41.4 L 301.28 41.4 L 323.18 41.4 L 323.18 47.6 Z";

fn lockup_shape(accent: Color, ink: Color) -> Shape {
    Shape::new()
        .fill_svg(LOCKUP_MARK_TOP_PATH, accent)
        .fill_svg(LOCKUP_MARK_BOTTOM_PATH, accent)
        .fill_svg(LOCKUP_WORDMARK_PATH, ink)
        .view_box(323.18, 82.6)
}

pub fn emc2_lockup(dark: bool, accent: Color, ink: Color) -> rune::El {
    let element = canvas(lockup_shape(accent, ink)).size(94.0, 24.0);
    if dark {
        element.key("emc2-lockup-dark")
    } else {
        element.key("emc2-lockup-light")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ICONS: &[&rune::Icon] = &[
        &EMC2_MARK,
        &TODAY,
        &PROJECTS,
        &CALENDAR,
        &AGENT,
        &CONTACTS,
        &INBOX,
        &SENT,
        &DRAFTS,
        &SCHEDULED,
        &SNOOZED,
        &HANDLED,
        &ARCHIVE,
        &ALL_MAIL,
        &TRASH,
        &SETTINGS,
        &SIDEBAR_TOGGLE,
        &TAB_PRIMARY,
        &TAB_SOCIAL,
        &TAB_PROMOTIONS,
        &TAB_NEWSLETTERS,
        &TAB_TRANSACTIONS,
        &TAB_UPDATES,
        &COMPOSE,
        &SEARCH,
        &COMMANDS,
        &SYNC,
        &IMAGES,
        &IMAGES_OFF,
        &PRIVACY,
        &PRIVACY_OFF,
        &REPLY,
        &REPLY_ALL,
        &FORWARD,
        &STAR,
        &STAR_ACTIVE,
        &PIN,
        &ARROW_LEFT,
        &TASK_SQUARE,
        &SUN,
        &UNREAD,
        &TEACH,
        &MORE,
        &SEND,
        &CLOCK,
        &ATTACH,
        &CHECK,
        &IMPORTANT,
        &BELL,
        &CLOSE,
        &PLUS,
        &CHEVRON_LEFT,
        &CHEVRON_RIGHT,
        &CHEVRON_DOWN,
        &CHEVRON_UP,
        &FILTER,
        &SPARKLES,
        &SHIELD,
        &KEY,
        &DOWNLOAD,
        &UPLOAD,
        &EXTERNAL_LINK,
        &MINUS,
        &KEYBOARD,
    ];

    #[test]
    fn every_requested_icon_is_defined_with_valid_viewbox() {
        assert_eq!(ALL_ICONS.len(), 64);
        let mut names = std::collections::HashSet::new();
        for icon in ALL_ICONS {
            assert!(names.insert(icon.name), "duplicate icon name {}", icon.name);
            assert!(!icon.body.is_empty(), "empty icon body {}", icon.name);
            let view_box = icon
                .view_box()
                .unwrap_or_else(|| panic!("invalid viewBox for {}", icon.name));
            assert!(view_box[2] > 0.0 && view_box[3] > 0.0);
        }
    }

    #[test]
    fn brand_mark_uses_source_viewbox() {
        assert_eq!(EMC2_MARK.view_box(), Some([0.0, 0.0, 100.0, 100.0]));
        assert!(EMC2_MARK.body.contains("M98.71 23"));
        assert!(EMC2_MARK.body.contains("M1.29 77"));
    }

    #[test]
    fn vector_lockup_shape_preserves_asset_geometry() {
        let shape = lockup_shape(Color::WHITE, Color::BLACK);
        assert!(!shape.is_empty());
        assert_eq!(shape.view_box, Some([323.18, 82.6]));
        let _element = emc2_lockup(true, Color::WHITE, Color::BLACK);
        let _element = emc2_lockup(false, Color::BLACK, Color::WHITE);
    }

    #[test]
    fn lockup_paths_parse_to_nonempty_paths() {
        for path in [
            LOCKUP_MARK_TOP_PATH,
            LOCKUP_MARK_BOTTOM_PATH,
            LOCKUP_WORDMARK_PATH,
        ] {
            let shape = Shape::new().fill_svg(path, Color::WHITE);
            assert!(!shape.is_empty());
        }
    }
}

stroke_icon!(
    AT_SIGN,
    "emc2-at-sign",
    r#"<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/>"#
);
stroke_icon!(
    CPU,
    "emc2-cpu",
    r#"<rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><path d="M9 1v3M15 1v3M9 20v3M15 20v3M1 9h3M1 15h3M20 9h3M20 15h3"/>"#
);
stroke_icon!(
    PLUG,
    "emc2-plug",
    r#"<path d="M9 7V2M15 7V2"/><path d="M7 7h10v4a5 5 0 0 1-10 0V7z"/><path d="M12 16v6"/>"#
);
stroke_icon!(
    SORT,
    "emc2-sort",
    r#"<path d="M11 5h10M11 9h7M11 13h4M3 17l3 3 3-3M6 5v16"/>"#
);
stroke_icon!(
    PALETTE,
    "emc2-palette",
    r#"<path d="M12 22a10 10 0 1 1 10-10c0 2.5-1.5 4-4 4h-2a2 2 0 0 0-1.5 3.3c.5.6.5 1.7-.5 2.7z"/><circle cx="7.5" cy="11.5" r="1"/><circle cx="10.5" cy="7.5" r="1"/><circle cx="15.5" cy="7.5" r="1"/><circle cx="17.5" cy="11.5" r="1"/>"#
);
stroke_icon!(
    BELL,
    "emc2-bell",
    r#"<path d="M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15ZM10 20.5a2 2 0 0 0 4 0"/>"#
);
stroke_icon!(
    INFO,
    "emc2-info",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4M12 8h.01"/>"#
);
