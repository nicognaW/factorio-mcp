//! Crisp 16x16 inline SVG icons for the Factorio MCP Rune GUI.

use rune::Icon;

pub static BROADCAST: Icon = Icon {
    name: "fm-broadcast",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="1.6" fill="currentColor"/><path d="M5.2 5.2a4 4 0 0 0 0 5.6M10.8 5.2a4 4 0 0 1 0 5.6M3.1 3.1a7 7 0 0 0 0 9.8M12.9 3.1a7 7 0 0 1 0 9.8" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" fill="none"/>"#,
};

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

pub static BOLT: Icon = Icon {
    name: "fm-bolt",
    view: 16.0,
    body: r#"<path d="M9.2 1.8L3.8 8.8h4l-1 5.4 5.4-7h-4l1-5.4z" fill="currentColor"/>"#,
};

pub static FLASK: Icon = Icon {
    name: "fm-flask",
    view: 16.0,
    body: r#"<path d="M6 2.2h4M6.8 2.2v3.6L3.4 12a1.4 1.4 0 0 0 1.2 2h6.8a1.4 1.4 0 0 0 1.2-2L9.2 5.8V2.2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M5 10.5h6" stroke="currentColor" stroke-width="1.2" opacity="0.8"/>"#,
};

pub static FACTORY: Icon = Icon {
    name: "fm-factory",
    view: 16.0,
    body: r#"<path d="M2.2 13.5V6.5l3.6 2.2V6.5l3.6 2.2V3.5h4.4v10H2.2z" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" fill="none"/><path d="M11 6h1.2M11 8.5h1.2" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

pub static BOT: Icon = Icon {
    name: "fm-bot",
    view: 16.0,
    body: r#"<rect x="3" y="4.5" width="10" height="8" rx="2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M8 2v2.5M6 8.3h.2M9.8 8.3h.2M6 10.6h4" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};
