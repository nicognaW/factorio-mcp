//! Crisp 16x16 inline SVG icons for the Factorio MCP Rune GUI.

use rune::Icon;

pub static COMPASS: Icon = Icon {
    name: "fm-compass",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M10.8 5.2L9.2 9.2L5.2 10.8L6.8 6.8Z" fill="currentColor"/>"#,
};

pub static SLIDERS: Icon = Icon {
    name: "fm-sliders",
    view: 16.0,
    body: r#"<path d="M2.5 4.5H13.5M2.5 8H13.5M2.5 11.5H13.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="5.5" cy="4.5" r="1.5" fill="currentColor"/><circle cx="10.5" cy="8" r="1.5" fill="currentColor"/><circle cx="7" cy="11.5" r="1.5" fill="currentColor"/>"#,
};

pub static WRENCH: Icon = Icon {
    name: "fm-wrench",
    view: 16.0,
    body: r#"<path d="M10.8 2.4a3.4 3.4 0 0 0-3.9 4.5L3 10.8a1.4 1.4 0 0 0 2 2l3.9-3.9a3.4 3.4 0 0 0 4.5-3.9l-1.9 1.9-1.6-1.6 1.9-1.9z" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" fill="none"/>"#,
};

pub static TERMINAL: Icon = Icon {
    name: "fm-terminal",
    view: 16.0,
    body: r#"<rect x="2" y="3" width="12" height="10" rx="2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M4.8 6.3L6.8 8l-2 1.7M8 10h3.2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static BLUEPRINT: Icon = Icon {
    name: "fm-blueprint",
    view: 16.0,
    body: r#"<rect x="2.5" y="2.5" width="11" height="11" rx="1.8" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M5.5 2.5V13.5M10.5 2.5V13.5M2.5 5.5H13.5M2.5 10.5H13.5" stroke="currentColor" stroke-width="0.9" opacity="0.65"/>"#,
};

pub static ACTIVITY: Icon = Icon {
    name: "fm-activity",
    view: 16.0,
    body: r#"<path d="M2 8.5h2.5l1.6-4 2.4 7 1.8-4.5L11.6 8.5H14" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static PLAY: Icon = Icon {
    name: "fm-play",
    view: 16.0,
    body: r#"<path d="M5 3.5L12.5 8L5 12.5Z" fill="currentColor"/>"#,
};

pub static COPY: Icon = Icon {
    name: "fm-copy",
    view: 16.0,
    body: r#"<rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1.4" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M3.5 10.5H3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1h6.5a1 1 0 0 1 1 1v.5" stroke="currentColor" stroke-width="1.2" fill="none"/>"#,
};

pub static REFRESH: Icon = Icon {
    name: "fm-refresh",
    view: 16.0,
    body: r#"<path d="M12.8 7.5A4.8 4.8 0 1 1 11.4 4.3M12.8 2.8V5.5H10.1" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static CHECK_CIRCLE: Icon = Icon {
    name: "fm-check-circle",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M5.4 8.1l1.8 1.8 3.6-3.8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static ALERT: Icon = Icon {
    name: "fm-alert",
    view: 16.0,
    body: r#"<path d="M8 2.5L13.8 12.8H2.2L8 2.5z" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" fill="none"/><path d="M8 6.4v3.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/><circle cx="8" cy="11.2" r="0.7" fill="currentColor"/>"#,
};

pub static SUN_MOON: Icon = Icon {
    name: "fm-theme",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M8 2.5a5.5 5.5 0 0 0 0 11V2.5z" fill="currentColor"/>"#,
};

pub static GEAR: Icon = Icon {
    name: "fm-gear",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.5" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M8 1.8v1.8M8 12.4v1.8M1.8 8h1.8M12.4 8h1.8M3.6 3.6l1.3 1.3M11.1 11.1l1.3 1.3M12.4 3.6l-1.3 1.3M4.9 11.1l-1.3 1.3" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};
