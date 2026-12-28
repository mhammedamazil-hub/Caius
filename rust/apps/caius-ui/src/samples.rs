//! Words and pages of the browser preview. See `engine.rs`.
use caius_types::Plan;

/// First messages of the sample chats, oldest first.
pub const RECENT: [&str; 4] = [
    "Plan my next project launch",
    "Create a 3D scene with a floating cube",
    "Explain quantum computing simply",
    "Design a modern hero section",
];

pub const SKILLS: [(&str, &str); 7] = [
    ("plan", "Break a task into steps before starting it."),
    ("review", "Read a change and point out what could go wrong."),
    ("verify", "Prove that work is finished with real command output."),
    ("ui-check", "Look over an interface for layout and wording problems."),
    ("security-check", "Look for common security mistakes."),
    ("handoff", "Write down what the next person needs to know."),
    ("skill-creator", "Turn a repeated task into a new skill."),
];

pub const QUANTUM: &str = "## The short version

A normal computer works with **bits**. Each one is a 0 or a 1, like a coin lying on a table.

A quantum computer works with **qubits**. A qubit is more like a coin that is still spinning: until you look, it is a mix of heads and tails. That mix is called **superposition**.

## Why that helps

Qubits can also be linked, so that measuring one tells you something about another. This is **entanglement**. A quantum program arranges these links so that wrong answers cancel out and the right one becomes likely.

## What it is good for

It is not a faster laptop. It helps with a few specific problems, such as simulating molecules or finding the factors of very large numbers. For email and spreadsheets, a normal computer wins.";

pub const SCRIPT: &str = r#"Here is a small script that renames photos by the date they were changed. It only prints the new names until you add `--apply`.

```python
from datetime import datetime
from pathlib import Path
import sys

folder = Path(sys.argv[1])
apply = "--apply" in sys.argv

for n, photo in enumerate(sorted(folder.glob("*.jpg")), 1):
    day = datetime.fromtimestamp(photo.stat().st_mtime)
    new = photo.with_name(f"{day:%Y-%m-%d}_{n:03}.jpg")
    print(f"{photo.name} -> {new.name}")
    if apply and not new.exists():
        photo.rename(new)
```

I would like to try it without changing anything first."#;

pub const SCRIPT_OUTPUT: &str =
    "IMG_4410.jpg -> 2026-03-02_001.jpg\nIMG_4411.jpg -> 2026-03-02_002.jpg\nIMG_4467.jpg -> 2026-03-09_003.jpg\n";

pub const SCRIPT_DONE: &str =
    "The names look right and no file was changed. Run it again with `--apply` to rename the photos.

The command output above is simulated. In the desktop app, Caius runs the real command after you allow it.";

pub const PLAN_DONE: &str = "That is the whole plan, checked off to show how progress looks. In the desktop app each step is real work, and a step counts as done only after its check passes.";

pub const GENERIC: &str =
    "This is a sample reply, because no model is connected yet. Nothing you wrote was sent to one.

## Connect one in a minute

Open **Account** and choose what fits you:

- **An API key.** Paste it, and the newest models of that company appear.
- **Your own provider.** Any address that speaks one of six common formats.
- **A model on this device.** Ollama and LM Studio are found for you, and OmniRoute can be set up with one tap.
- **Your Claude, ChatGPT or Google plan**, through the maker's own program on your computer.

After that, this same message gets a real answer.";

/// What follows "for" or "about" in a request, if it names something.
pub fn topic(text: &str) -> Option<String> {
    let low = text.to_ascii_lowercase();
    let (at, len) = [" for ", " about "].iter().find_map(|w| low.find(w).map(|i| (i, w.len())))?;
    let t = text[at + len..].lines().next()?.trim().trim_end_matches(['.', '!', '?']);
    let bare = t.split_whitespace().next()?;
    (!matches!(bare.to_ascii_lowercase().as_str(), "me" | "us" | "it")).then(|| {
        let mut c = t.chars();
        let first = c.next().map(|f| f.to_uppercase().to_string()).unwrap_or_default();
        caius_types::clip(&(first + c.as_str()), 60).to_string()
    })
}

pub fn plan(goal: &str) -> Plan {
    let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    Plan {
        goal: format!("Plan: {goal}"),
        steps: list(&[
            "Write down the result you want in one sentence",
            "List what already exists and what is missing",
            "Build the smallest version that someone can use",
            "Show it to three people and note where they stop",
            "Fix those points, then share it widely",
        ]),
        files: vec![],
        risks: list(&["Scope grows before anyone has tried it"]),
        verification: "Three people finish the main task without help.".into(),
    }
}

fn escape(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A page to show beside the chat: (file name, HTML, what the reply says).
pub fn page(text: &str, topic: Option<&str>) -> (String, String, &'static str) {
    let low = text.to_lowercase();
    if low.contains("3d") {
        return (
            "scene.html".into(),
            CUBE.into(),
            "Here is a small scene: a cube that floats and turns above its shadow. It uses only CSS transforms, so there is nothing to install. Hover over it to pause.",
        );
    }
    if low.contains("poster") {
        let title = escape(topic.unwrap_or("Night of new ideas"));
        return (
            "poster.html".into(),
            POSTER.replace("{title}", &title),
            "Here is a first version of your poster. The title carries the design, and the details sit in one line at the bottom. The date and place are placeholders, so replace them with yours.",
        );
    }
    (
        "hero.html".into(),
        HERO.into(),
        "Here is a hero section with one clear message and one main action. The picture is drawn with CSS, so the page loads at once. It also works on a phone.",
    )
}

const HERO: &str = r##"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Hero</title>
<style>*{box-sizing:border-box}body{margin:0;min-height:100vh;background:#f4efe6;color:#1f2a24;font:17px/1.5 Georgia,serif;display:flex;flex-direction:column}
nav{display:flex;justify-content:space-between;padding:28px 6vw;font-family:system-ui,sans-serif;font-size:15px}
main{flex:1;display:grid;grid-template-columns:repeat(auto-fit,minmax(280px,1fr));gap:40px;align-items:center;padding:16px 6vw 56px}
h1{font-size:clamp(40px,7vw,76px);line-height:1;letter-spacing:-.03em;font-weight:400;margin:0 0 20px}p{max-width:36ch;margin:0 0 28px}
a{display:inline-block;background:#1f4d3a;color:#fff;padding:14px 24px;border-radius:4px;text-decoration:none;font:500 16px system-ui,sans-serif}
.art{aspect-ratio:1;max-height:440px;border-radius:50% 50% 8px 8px;overflow:hidden;position:relative;background:#e9b872}
.art:before,.art:after{content:"";position:absolute;border-radius:50%}.art:before{width:34%;aspect-ratio:1;background:#d5573b;left:48%;top:20%}
.art:after{width:150%;height:80%;background:#1f4d3a;left:-40%;top:62%;box-shadow:120px 60px 0 #2f6b50}</style>
<nav><b>Fieldhouse</b><span>Cabins &nbsp; Journal</span></nav><main><div><h1>Wake up where the road ends.</h1><p>Eleven quiet cabins in the hills, each a short walk from the next and a long way from everything else.</p><a href="#">See open dates</a></div><div class="art"></div></main></html>"##;

const POSTER: &str = r##"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Poster</title>
<style>*{box-sizing:border-box}body{margin:0;min-height:100vh;display:grid;place-items:center;background:#d9d5cc;padding:20px;font-family:"Helvetica Neue",Arial,sans-serif}
.p{width:min(100%,480px);aspect-ratio:5/7;background:#f7412b;color:#fff3dc;padding:7%;display:flex;flex-direction:column;justify-content:space-between;position:relative;overflow:hidden;box-shadow:0 16px 40px #0003}
.p:before{content:"";position:absolute;width:95%;aspect-ratio:1;border-radius:50%;background:#1b1a3a;right:-28%;top:26%}.p:after{content:"";position:absolute;width:44%;aspect-ratio:1;border-radius:50%;background:#ffc53a;left:14%;top:46%}
h1{font-size:clamp(34px,10vw,60px);line-height:.95;letter-spacing:-.04em;margin:0;position:relative;z-index:1;overflow-wrap:anywhere}footer{position:relative;z-index:1;display:flex;justify-content:space-between;gap:16px;font-weight:600;font-size:15px}</style>
<div class="p"><h1>{title}</h1><footer><span>Friday, 8 pm</span><span>Your venue here</span></footer></div></html>"##;

const CUBE: &str = r##"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Scene</title>
<style>body{margin:0;height:100vh;display:grid;place-items:center;background:linear-gradient(#cfe3ea 60%,#b4ccd4 60%);perspective:900px;overflow:hidden}
.w{animation:f 4s ease-in-out infinite alternate;transform-style:preserve-3d}.c{width:150px;height:150px;position:relative;transform-style:preserve-3d;animation:t 14s linear infinite}
.c i{position:absolute;inset:0;border-radius:6px}.c i:nth-child(1){background:#e4572e;transform:translateZ(75px)}.c i:nth-child(2){background:#b93f1d;transform:rotateY(90deg) translateZ(75px)}
.c i:nth-child(3){background:#e4572e;transform:rotateY(180deg) translateZ(75px)}.c i:nth-child(4){background:#b93f1d;transform:rotateY(-90deg) translateZ(75px)}.c i:nth-child(5){background:#ff8a5c;transform:rotateX(90deg) translateZ(75px)}.c i:nth-child(6){background:#7a2a14;transform:rotateX(-90deg) translateZ(75px)}
.s{width:190px;height:34px;border-radius:50%;background:#28434d55;filter:blur(9px);margin:90px 0 0 -20px;animation:s 4s ease-in-out infinite alternate}
body:hover *{animation-play-state:paused}@keyframes t{from{transform:rotateX(-24deg) rotateY(0)}to{transform:rotateX(-24deg) rotateY(360deg)}}@keyframes f{to{transform:translateY(-34px)}}@keyframes s{to{transform:scale(.8);opacity:.6}}
@media(prefers-reduced-motion:reduce){*{animation:none!important}.c{transform:rotateX(-24deg) rotateY(35deg)}}</style>
<div><div class="w"><div class="c"><i></i><i></i><i></i><i></i><i></i><i></i></div></div><div class="s"></div></div></html>"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topics_are_found_and_escaped() {
        assert_eq!(topic("Create a professional poster for a jazz night!").as_deref(), Some("A jazz night"));
        assert_eq!(topic("Write a Python script for me"), None);
        let (_, body, _) = page("poster", topic("poster for <script>x</script>").as_deref());
        assert!(!body.contains("<script"), "words from the request never become markup");
    }
}

/// A scripted coworker, so the side panel can be seen without a model.
pub const COWORK_START: &str = "I will take this as a small piece of work: plan it, do it step by step, and leave you a result. You can follow each step in the side panel.";
pub const COWORK_TOOLS: [(&str, &str); 3] = [
    ("Look at the working folder", "notes.md (2 KB)\nnumbers.csv (6 KB)\nbrief.pdf (180 KB)"),
    ("Read notes.md", "Goals, open questions and three deadlines."),
    ("Compare the numbers", "3 of 42 rows need a second look."),
];
pub const COWORK_DOC: &str = "# @TASK@

> This is a sample result. Connect a model to get real work done.

## In short

- **What was asked:** @TASK@
- **What was used:** three sample files
- **Still open:** two questions for you

## Findings

| Topic | Result | Confidence |
|---|---|---|
| Goals | Clear, three of them | High |
| Numbers | 3 of 42 rows look unusual | Medium |
| Deadlines | One is close | High |

## Next steps

- [x] Read the files
- [x] Compare the numbers
- [ ] Confirm the three unusual rows
- [ ] Choose a date for the review
";
pub const COWORK_DONE: &str = "Done. The report is saved as an artifact, and all five steps are checked off. These steps were simulated: no model is connected yet. Under Account you can add one, and the same view then shows real work with your files and apps.";
