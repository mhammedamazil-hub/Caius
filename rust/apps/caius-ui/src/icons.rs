//! Line icons and the Caius flame, drawn inline so the interface loads no image files.
//! Icon paths come from Lucide (ISC licence, see docs/THIRD_PARTY.md).
use leptos::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn paths(name: &str) -> &'static str {
    match name {
        "plus" => r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#,
        "search" => r#"<path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/>"#,
        "folder" => {
            r#"<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#
        }
        "plugin" => {
            r#"<path d="M15.39 4.39a1 1 0 0 0 1.68-.474 2.5 2.5 0 1 1 3.014 3.015 1 1 0 0 0-.474 1.68l1.683 1.682a2.414 2.414 0 0 1 0 3.414L19.61 15.39a1 1 0 0 1-1.68-.474 2.5 2.5 0 1 0-3.014 3.015 1 1 0 0 1 .474 1.68l-1.683 1.682a2.414 2.414 0 0 1-3.414 0L8.61 19.61a1 1 0 0 0-1.68.474 2.5 2.5 0 1 1-3.014-3.015 1 1 0 0 0 .474-1.68l-1.683-1.682a2.414 2.414 0 0 1 0-3.414L4.39 8.61a1 1 0 0 1 1.68.474 2.5 2.5 0 1 0 3.014-3.015 1 1 0 0 1-.474-1.68l1.683-1.682a2.414 2.414 0 0 1 3.414 0z"/>"#
        }
        "gear" => {
            r#"<path d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"/><circle cx="12" cy="12" r="3"/>"#
        }
        "chat" => {
            r#"<path d="M22 17a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 21.286V5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2z"/>"#
        }
        "panel" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>"#,
        "menu" => r#"<path d="M4 5h16"/><path d="M4 12h16"/><path d="M4 19h16"/>"#,
        "new" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M8 12h8"/><path d="M12 8v8"/>"#,
        "down" => r#"<path d="m6 9 6 6 6-6"/>"#,
        "right" => r#"<path d="m9 18 6-6-6-6"/>"#,
        "up" => r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#,
        "sparkle" => {
            r#"<path d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z"/>"#
        }
        "sparkles" => {
            r#"<path d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z"/><path d="M20 2v4"/><path d="M22 4h-4"/><circle cx="4" cy="20" r="2"/>"#
        }
        "code" => r#"<path d="m18 16 4-4-4-4"/><path d="m6 8-4 4 4 4"/><path d="m14.5 4-5 16"/>"#,
        "bulb" => {
            r#"<path d="M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5"/><path d="M9 18h6"/><path d="M10 22h4"/>"#
        }
        "download" => {
            r#"<path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/>"#
        }
        "stop" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#,
        "close" => r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#,
        "clip" => {
            r#"<path d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551"/>"#
        }
        "plan" => {
            r#"<path d="M13 5h8"/><path d="M13 12h8"/><path d="M13 19h8"/><path d="m3 17 2 2 4-4"/><path d="m3 7 2 2 4-4"/>"#
        }
        "upload" => r#"<path d="m18 9-6-6-6 6"/><path d="M12 3v14"/><path d="M5 21h14"/>"#,
        "at" => r#"<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/>"#,
        "box" => {
            r#"<path d="M7 3h10"/><path d="M5 7h14"/><path d="M3.500 11h17l-1.100 8.200a2 2 0 0 1-2 1.800H6.600a2 2 0 0 1-2-1.800z"/><path d="M10 15h4"/>"#
        }
        "globe" => {
            r#"<circle cx="12" cy="12" r="10"/><path d="M12 2a14.500 14.500 0 0 0 0 20 14.500 14.500 0 0 0 0-20"/><path d="M2 12h20"/>"#
        }
        "sort" => r#"<path d="m21 16-4 4-4-4"/><path d="M17 20V4"/><path d="m3 8 4-4 4 4"/><path d="M7 4v16"/>"#,
        "edit" => {
            r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.500.830l-1.321 4.352a.500.500 0 0 0 .623.622l4.353-1.320a2 2 0 0 0 .830-.497z"/><path d="m15 5 4 4"/>"#
        }
        "left" => r#"<path d="m15 18-6-6 6-6"/>"#,
        "person" => {
            r#"<circle cx="12" cy="7.5" r="3.5"/><path d="M12 14c-4 0-7 1.8-7 4.3 0 1 .8 1.7 1.8 1.7h10.4c1 0 1.8-.7 1.8-1.7 0-2.5-3-4.3-7-4.3z"/>"#
        }
        "palette" => {
            r#"<path d="M12 3a9 8.6 0 0 0 0 17.4c1.500 0 2.200-.9 2.200-2 0-1.600-1-1.900-1-3.200 0-1.100.9-1.700 2-1.700H18c1.800 0 3-1.200 3-3C21 6.300 17 3 12 3z"/><circle cx="7.500" cy="11" r=".6"/><circle cx="11" cy="7.500" r=".6"/><circle cx="15.500" cy="8" r=".6"/>"#
        }
        "bell-desk" => r#"<path d="M4 16a8 8 0 0 1 16 0z"/><path d="M12 8V5"/><path d="M10 5h4"/><path d="M3 20h18"/>"#,
        "case" => {
            r#"<rect width="19" height="13.500" x="2.500" y="6.500" rx="2.500"/><path d="M8.500 6.500V5A1.500 1.500 0 0 1 10 3.500h4A1.500 1.500 0 0 1 15.500 5v1.500"/>"#
        }
        "bell" => {
            r#"<path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .740-1.673C19.410 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>"#
        }
        "shield" => {
            r#"<path d="M20 13c0 5-3.500 7.500-7.660 8.950a1 1 0 0 1-.670-.010C7.500 20.500 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.500-1.200 6.240-2.720a1.170 1.170 0 0 1 1.520 0C14.510 3.810 17 5 19 5a1 1 0 0 1 1 1z"/><rect width="6" height="4.500" x="9" y="11.500" rx="1"/><path d="M10.200 11.500V10a1.800 1.800 0 0 1 3.600 0v1.500"/>"#
        }
        "heart" => {
            r#"<path d="M2 9.500a5.500 5.500 0 0 1 9.591-3.676.56.56 0 0 0 .818 0A5.490 5.490 0 0 1 22 9.500c0 2.290-1.500 4-3 5.500l-5.492 5.313a2 2 0 0 1-3 .019L5 15c-1.500-1.500-3-3.200-3-5.500"/>"#
        }
        "plug" => {
            r#"<path d="m19 5 3-3"/><path d="m2 22 3-3"/><path d="M6.300 20.300a2.400 2.400 0 0 0 3.400 0L12 18l-6-6-2.300 2.300a2.400 2.400 0 0 0 0 3.400z"/><path d="m18 12 2.300-2.300a2.400 2.400 0 0 0 0-3.400l-2.600-2.600a2.400 2.400 0 0 0-3.400 0L12 6z"/><path d="m7.500 13.500 2.500-2.500"/><path d="m10.500 16.500 2.500-2.500"/>"#
        }
        "phone" => r#"<rect width="14" height="20" x="5" y="2" rx="2.500"/><path d="M12 18h.01"/>"#,
        "mic" => {
            r#"<rect width="6" height="12" x="9" y="2.500" rx="3"/><path d="M19 10.500v1a7 7 0 0 1-14 0v-1"/><path d="M12 18.500V22"/>"#
        }
        "link" => {
            r#"<path d="M10 13a5 5 0 0 0 7.540.540l3-3a5 5 0 0 0-7.070-7.070l-1.720 1.710"/><path d="M14 11a5 5 0 0 0-7.540-.540l-3 3a5 5 0 0 0 7.070 7.070l1.710-1.710"/>"#
        }
        "braces" => {
            r#"<path d="M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.100.900 2 2 2h1"/><path d="M16 21h1a2 2 0 0 0 2-2v-5c0-1.100.900-2 2-2a2 2 0 0 1-2-2V5a2 2 0 0 0-2-2h-1"/>"#
        }
        "check" => r#"<path d="M20 6 9 17l-5-5"/>"#,
        "file" => {
            r#"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>"#
        }
        "sun" => {
            r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/>"#
        }
        "moon" => {
            r#"<path d="M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401"/>"#
        }
        "system" => {
            r#"<rect width="20" height="14" x="2" y="3" rx="2"/><line x1="8" x2="16" y1="21" y2="21"/><line x1="12" x2="12" y1="17" y2="21"/>"#
        }
        "trash" => {
            r#"<path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>"#
        }
        "speaker" => {
            r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#
        }
        "thumb-up" => {
            r#"<path d="M7 10v12"/><path d="M15 5.88 14 10h5.83a2 2 0 0 1 1.92 2.56l-2.33 8A2 2 0 0 1 17.5 22H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h2.76a2 2 0 0 0 1.79-1.11L12 2a3.13 3.13 0 0 1 3 3.88Z"/>"#
        }
        "thumb-down" => {
            r#"<path d="M17 14V2"/><path d="M9 18.12 10 14H4.17a2 2 0 0 1-1.92-2.56l2.33-8A2 2 0 0 1 6.5 2H20a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2.76a2 2 0 0 0-1.79 1.11L12 22a3.13 3.13 0 0 1-3-3.88Z"/>"#
        }
        "copy" => {
            r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#
        }
        "cards" => {
            r#"<rect width="9" height="13" x="3" y="6" rx="2"/><path d="M12 8.500 18 7a2 2 0 0 1 2.400 1.500l1.600 7a2 2 0 0 1-1.500 2.400L14 19.500"/>"#
        }
        "note" => r#"<path d="M6 21a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h8l6 6v10a2 2 0 0 1-2 2z"/><path d="M14 3v6h6"/>"#,
        "easel" => {
            r#"<path d="M3 4h18"/><path d="M4.500 4v10a1.500 1.500 0 0 0 1.500 1.500h12a1.500 1.500 0 0 0 1.500-1.500V4"/><path d="m8.500 20.500 3.500-5 3.500 5"/>"#
        }
        "gift" => {
            r#"<rect width="18" height="4.500" x="3" y="8" rx="1"/><path d="M5 12.500V20a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-7.500"/><path d="M12 8v13"/><path d="M12 8S10.500 3 8 3.500 6.500 8 12 8zm0 0s1.500-5 4-4.500S17.500 8 12 8z"/>"#
        }
        "arrow" => r#"<path d="M5 12h14"/><path d="m13 6 6 6-6 6"/>"#,
        "out" => {
            r#"<path d="M14 4h6v6"/><path d="M20 4 11 13"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>"#
        }
        "dots" => {
            r#"<circle cx="5.500" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="18.500" cy="12" r="1"/>"#
        }
        "pin" => {
            r#"<path d="M12 16.500V22"/><path d="M8.500 3h7l-1 6 3 3.500v1a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-1L9.500 9z"/>"#
        }
        "lock" => {
            r#"<rect width="15" height="10" x="4.500" y="11" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/><path d="M12 15v2"/>"#
        }
        "key" => {
            r#"<circle cx="15.500" cy="8.500" r="5"/><path d="m11.800 12.200-8.300 8.300v-3.500h2.500v-2.500h2.500v-2"/><path d="M17 7h.01"/>"#
        }
        "server" => {
            r#"<rect width="18" height="7.500" x="3" y="3.500" rx="2"/><rect width="18" height="7.500" x="3" y="13" rx="2"/><path d="M7 7.200h.01"/><path d="M7 16.800h.01"/>"#
        }
        "refresh" => {
            r#"<path d="M20 11a8 8 0 0 0-14-4.500L3.500 9"/><path d="M3.500 4v5h5"/><path d="M4 13a8 8 0 0 0 14 4.500l2.500-2.500"/><path d="M20.500 20v-5h-5"/>"#
        }
        "eye" => {
            r#"<path d="M2 12s3.600-7 10-7 10 7 10 7-3.600 7-10 7-10-7-10-7z"/><circle cx="12" cy="12" r="2.800"/>"#
        }
        "eye-off" => {
            r#"<path d="M10 5.200A9.800 9.800 0 0 1 12 5c6.400 0 10 7 10 7a18 18 0 0 1-2.700 3.700"/><path d="M6.300 6.300A17.500 17.500 0 0 0 2 12s3.600 7 10 7a10 10 0 0 0 5.700-1.800"/><path d="m3 3 18 18"/>"#
        }
        "chip" => {
            r#"<rect width="12" height="12" x="6" y="6" rx="2"/><path d="M9.500 2.500V6M14.500 2.500V6M9.500 18v3.500M14.500 18v3.500M2.500 9.500H6M2.500 14.500H6M18 9.500h3.500M18 14.500h3.500"/>"#
        }
        "route" => {
            r#"<circle cx="5.500" cy="18" r="2.500"/><circle cx="18.500" cy="6" r="2.500"/><path d="M8 18h7.500a3.500 3.500 0 0 0 0-7h-7a3.500 3.500 0 0 1 0-7H16"/>"#
        }
        "clock" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.500 2"/>"#,
        "filter" => r#"<path d="M4 6h16"/><path d="M7 12h10"/><path d="M10 18h4"/>"#,
        _ => "",
    }
}

#[component]
pub fn Icon(name: &'static str) -> impl IntoView {
    view! { <svg class="ico" viewBox="0 0 24 24" aria-hidden="true" inner_html=paths(name)></svg> }
}

const LIGHT: &str = r#"<path d="M50 0C58 8 71 20 71 34C71 52 58 58 44 68C30 78 23 87 23 97C23 106 30 112 38 112C49 112 58 104 58 95C58 90 54 87 51 87C52 82 62 78 66 70C70 62 72 53 84 52C96 51 103 62 103 75C103 102 80 122 51 122C20 122 0 102 0 74C0 52 14 42 28 31C40 22 48 12 50 0Z"/>"#;
const DARK: &str = r##"<defs><linearGradient id="ID" x1=".7" y1="0" x2=".3" y2="1"><stop stop-color="#8b9cff"/><stop offset=".6" stop-color="#7587f5"/><stop offset="1" stop-color="#454f8f"/></linearGradient></defs><path fill="url(#ID)" d="M48 0C58 10 68 20 68 32C68 45 55 50 42 58C28 67 20 84 27 101C10 96 0 80 0 62C0 42 18 32 30 22C38 15 45 8 48 0Z"/><path fill="#8193ff" d="M78 49C88 56 91 64 91 72C91 92 70 102 40 102C50 96 59 88 59 80C59 75 54 72 46 71C58 64 70 58 78 49Z"/>"##;

/// One outline of a burning flame. Waves travel up it and grow with height, so the base stays
/// and the tip licks. `t` runs from 0 to 1 and ends where it began.
fn lick(d: &str, height: f64, t: f64) -> String {
    use std::f64::consts::TAU;
    let mut out = String::new();
    let mut point = Vec::with_capacity(2);
    let mut number = String::new();
    // Every number belongs to an x y pair: the marks use only absolute M and C.
    for c in d.chars().chain([' ']) {
        if c.is_ascii_digit() || c == '.' || c == '-' {
            number.push(c);
            continue;
        }
        if let Ok(n) = number.parse::<f64>() {
            point.push(n);
        }
        number.clear();
        if let [x, y] = point[..] {
            let up = (1.0 - y / height).clamp(0.0, 1.0);
            let wave = (TAU * (y / height * 1.1 + t)).sin() + 0.45 * (TAU * (y / height * 2.3 + 2.0 * t)).sin();
            let rise = (TAU * (t + 0.2)).sin() + 0.5 * (TAU * (3.0 * t + x / 90.0)).sin();
            out.push_str(&format!("{:.1} {:.1} ", x + 8.5 * up.powf(1.3) * wave, y - 7.0 * up.powi(2) * rise));
            point.clear();
        }
        if c.is_ascii_alphabetic() {
            out.push(c);
        }
    }
    out.trim_end().to_string()
}

/// Add the movement to every path of a drawing.
fn burning(body: &str, height: f64) -> String {
    let mut out = String::new();
    for (i, part) in body.split(" d=\"").enumerate() {
        let Some((d, rest)) = part.split_once("\"/>").filter(|_| i > 0) else {
            out.push_str(part);
            continue;
        };
        let frames: Vec<String> = (0..=16).map(|f| lick(d, height, f64::from(f) / 16.0)).collect();
        out.push_str(&format!(
            " d=\"{d}\"><animate attributeName=\"d\" dur=\"1.9s\" repeatCount=\"indefinite\" values=\"{}\"/></path>{rest}",
            frames.join(";")
        ));
    }
    out
}

/// The mark, burning. A still copy takes its place when motion is reduced. Light and dark draw
/// the mark differently; the style sheet shows the right one.
#[component]
pub fn Flame() -> impl IntoView {
    // Each copy needs its own gradient: one that lives in a hidden copy does not paint.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = format!("blade{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let draw = |body: &str, w: u32, h: u32| {
        let (a, b, c, y) = (w * 2 / 5, w * 3 / 5, w * 4 / 5, h / 3);
        format!(
            r#"<g class="still">{body}</g><g class="burn">{}</g><g class="sparks"><circle cx="{a}" cy="{y}" r="2.4"/><circle cx="{b}" cy="{y}" r="1.8"/><circle cx="{c}" cy="{y}" r="2.1"/></g>"#,
            burning(&body.replace(&id, &format!("{id}b")), f64::from(h))
        )
    };
    let dark = draw(&DARK.replace("ID", &id), 92, 103);
    let light = draw(LIGHT, 103, 122);
    view! {
        <svg class="flame on-light" viewBox="0 0 103 122" aria-hidden="true" inner_html=light></svg>
        <svg class="flame on-dark" viewBox="0 0 92 103" aria-hidden="true" inner_html=dark></svg>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flame_moves_at_the_tip_and_loops() {
        let d = "M50 0C58 8 71 20 50 122";
        assert_eq!(lick(d, 122.0, 0.0), lick(d, 122.0, 1.0));
        assert_ne!(lick(d, 122.0, 0.0), lick(d, 122.0, 0.3));
        assert!(lick(d, 122.0, 0.3).ends_with("50.0 122.0"), "the base stays");
        for body in [LIGHT, DARK] {
            let b = burning(body, 122.0);
            assert_eq!(b.matches("<animate").count(), body.matches(" d=").count());
            assert_eq!(b.matches("<path").count(), b.matches("</path>").count());
        }
    }
}
