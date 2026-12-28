//! Choices kept on this device: how Caius looks, reads and behaves.
use crate::bridge::{recall, remember};
use leptos::prelude::*;

/// (stored word, label)
pub type Choices = &'static [(&'static str, &'static str)];
pub const FONTS: Choices = &[("", "Google Sans"), ("system", "System"), ("serif", "Serif"), ("mono", "Monospace")];
pub const REPLY_FONTS: Choices = &[
    ("", "Same as interface"),
    ("sans", "Google Sans"),
    ("system", "System"),
    ("serif", "Serif"),
    ("mono", "Monospace"),
];
pub const MOTION: Choices = &[("", "System"), ("full", "Full"), ("less", "Reduced")];
pub const CONTRAST: Choices = &[("", "System"), ("normal", "Standard"), ("more", "High")];
pub const POPUPS: Choices = &[("", "Auto-dismiss"), ("stay", "Stay until closed")];
pub const BREAKS: Choices =
    &[("", "Off"), ("30", "Every 30 minutes"), ("60", "Every hour"), ("90", "Every 90 minutes")];
pub const VOICES: Choices = &[("", "Fast (40 MB)"), ("base", "More accurate (76 MB)")];

/// A choice between words, or an on/off switch stored as "1" and "0".
pub struct Pref<T: Send + Sync + 'static> {
    key: &'static str,
    pub now: RwSignal<T>,
}

impl<T: Send + Sync + 'static> Clone for Pref<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Send + Sync + 'static> Copy for Pref<T> {}

impl Pref<String> {
    fn word(key: &'static str) -> Self {
        Pref { key, now: RwSignal::new(recall(key).unwrap_or_default()) }
    }
    pub fn set(self, v: String) {
        remember(self.key, &v);
        self.now.set(v);
    }
}
impl Pref<bool> {
    fn switch(key: &'static str, start: bool) -> Self {
        Pref { key, now: RwSignal::new(recall(key).map_or(start, |v| v == "1")) }
    }
    pub fn set(self, v: bool) {
        remember(self.key, if v { "1" } else { "0" });
        self.now.set(v);
    }
}

#[derive(Clone, Copy)]
pub struct Prefs {
    pub font: Pref<String>,
    pub reply: Pref<String>,
    pub motion: Pref<String>,
    pub contrast: Pref<String>,
    pub popups: Pref<String>,
    /// Keep only the latest messages in the page.
    pub dynamic: Pref<bool>,
    pub jump: Pref<bool>,
    pub keys: Pref<bool>,
    pub notify_done: Pref<bool>,
    pub notify_ask: Pref<bool>,
    pub breaks: Pref<String>,
    pub voice: Pref<String>,
    /// Offer the web tools to the model.
    pub web: Pref<bool>,
    /// Folder offered for new chats.
    pub folder: Pref<String>,
}

impl Prefs {
    pub fn load() -> Prefs {
        Prefs {
            font: Pref::word("font"),
            reply: Pref::word("reply"),
            motion: Pref::word("motion"),
            contrast: Pref::word("contrast"),
            popups: Pref::word("popups"),
            dynamic: Pref::switch("dynamic", true),
            jump: Pref::switch("jump", true),
            keys: Pref::switch("keys", true),
            notify_done: Pref::switch("notify-done", false),
            notify_ask: Pref::switch("notify-ask", false),
            breaks: Pref::word("breaks"),
            voice: Pref::word("voice"),
            web: Pref::switch("web", true),
            folder: Pref::word("folder"),
        }
    }

    /// The style sheet reads these from the root element.
    pub fn apply(self) {
        Effect::new(move |_| {
            let Some(root) = document().document_element() else { return };
            for p in [self.font, self.reply, self.motion, self.contrast] {
                let _ = root.set_attribute(&format!("data-{}", p.key), &p.now.get());
            }
        });
    }
}

/// One line of a settings page with a list to choose from.
#[component]
pub fn Choice(
    label: &'static str,
    #[prop(optional)] note: &'static str,
    pref: Pref<String>,
    of: Choices,
) -> impl IntoView {
    view! {
        <label class="line">
            <span class="what">{label}{(!note.is_empty()).then(|| view! { <small>{note}</small> })}</span>
            <span class="choose" data-word=pref.now>
                <select on:change=move |e| pref.set(event_target_value(&e))>
                    {of.iter().map(|(word, name)| view! { <option value=*word selected=pref.now.get_untracked() == *word>{*name}</option> }).collect_view()}
                </select>
                <crate::icons::Icon name="down"/>
            </span>
        </label>
    }
}

/// One line of a settings page with a switch.
#[component]
pub fn Switch(
    label: &'static str,
    #[prop(optional)] note: &'static str,
    pref: Pref<bool>,
    #[prop(optional)] then: Option<Callback<bool>>,
) -> impl IntoView {
    view! {
        <label class="line">
            <span class="what">{label}{(!note.is_empty()).then(|| view! { <small>{note}</small> })}</span>
            <input class="switch" type="checkbox" role="switch" prop:checked=pref.now on:change=move |e| {
                let on = event_target_checked(&e);
                pref.set(on);
                if let Some(f) = then { f.run(on) }
            }/>
        </label>
    }
}
