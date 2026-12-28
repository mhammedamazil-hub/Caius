//! Blue fire. It burns the opening screen away, and the old page whenever another one opens.
//! Rust moves the burning edge, once for each frame. The same numbers cut the old page and tell
//! the shader where to draw, so the flames always stand exactly on the edge.
use crate::*;
use std::cell::{Cell, RefCell};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::{HtmlCanvasElement, HtmlElement, WebGl2RenderingContext as Gl, WebGlUniformLocation};

/// The edge is known at this many places plus one. The shader has the same number.
const PLACES: usize = 120;
type Edge = [f32; PLACES + 1];

const SHAPE: &str = "#version 300 es\nin vec2 at;void main(){gl_Position=vec4(at,0.,1.);}";
const FLAMES: &str = include_str!("fire.glsl");

struct Stage {
    canvas: HtmlCanvasElement,
    gl: Gl,
    size: Option<WebGlUniformLocation>,
    time: Option<WebGlUniformLocation>,
    seed: Option<WebGlUniformLocation>,
    fuel: Option<WebGlUniformLocation>,
    edge: Option<WebGlUniformLocation>,
}

thread_local! {
    static STAGE: RefCell<Option<Stage>> = const { RefCell::new(None) };
    /// Counts fires. A new one puts out the one before.
    static TURN: Cell<u32> = const { Cell::new(0) };
}

/// Smooth random waves between -1 and 1.
fn wave(x: f64) -> f64 {
    let at = |i: f64| ((i * 127.1 + 311.7).sin() * 43_758.545).fract().abs() * 2.0 - 1.0;
    let (i, f) = (x.floor(), x - x.floor());
    let u = f * f * (3.0 - 2.0 * f);
    at(i) + (at(i + 1.0) - at(i)) * u
}

/// How high the fire has climbed in each place. `p` goes from 0 to 1. At 0 all of it is below the
/// window, at 1 all of it is above.
fn edge(p: f64, seed: f64, t: f64) -> Edge {
    // Paper burns unevenly, more so the longer it burns.
    let rough = (p * 4.0).min(1.0) * ((1.0 - p) * 6.0).min(1.0);
    std::array::from_fn(|i| {
        let x = i as f64 / PLACES as f64;
        let slow = wave(x * 2.1 + seed) * 0.10 + wave(x * 5.3 + seed * 3.0 + t * 0.35) * 0.05;
        let fine = wave(x * 13.0 + seed * 7.0 + t * 0.7) * 0.022
            + wave(x * 31.0 - t * 1.3) * 0.010
            + wave(x * 63.0 + seed) * 0.005;
        (-0.08 + p * 1.24 + (slow + fine) * rough) as f32
    })
}

/// The part of the old page that is not burnt yet.
fn cut(e: &Edge) -> String {
    let mut s = String::from("polygon(0% 0%,100% 0%");
    for (i, h) in e.iter().enumerate().rev() {
        s.push_str(&format!(",{:.2}% {:.2}%", i as f64 * 100.0 / PLACES as f64, (1.0 - f64::from(*h)) * 100.0));
    }
    s + ")"
}

fn now() -> f64 {
    js_sys::Date::now()
}

async fn frame() {
    let p = js_sys::Promise::new(&mut |done, _| {
        let _ = window().request_animation_frame(&done);
    });
    let _ = JsFuture::from(p).await;
}

/// Whether the visitor wants things to move.
fn still() -> bool {
    let root = document().document_element();
    let word = root.and_then(|r| r.get_attribute("data-motion")).unwrap_or_default();
    let asks = window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|m| m.matches());
    word == "less" || (asks && word != "full")
}

fn build() -> Option<Stage> {
    let canvas: HtmlCanvasElement = document().create_element("canvas").ok()?.unchecked_into();
    canvas.set_class_name("fire");
    let _ = canvas.set_attribute("aria-hidden", "true");
    let gl: Gl = canvas.get_context("webgl2").ok()??.unchecked_into();
    let program = gl.create_program()?;
    for (kind, text) in [(Gl::VERTEX_SHADER, SHAPE), (Gl::FRAGMENT_SHADER, FLAMES)] {
        let s = gl.create_shader(kind)?;
        gl.shader_source(&s, text);
        gl.compile_shader(&s);
        if gl.get_shader_parameter(&s, Gl::COMPILE_STATUS) != JsValue::TRUE {
            let _ = canvas.set_attribute("data-trouble", &gl.get_shader_info_log(&s).unwrap_or_default());
            return None;
        }
        gl.attach_shader(&program, &s);
    }
    gl.link_program(&program);
    gl.use_program(Some(&program));
    // Two triangles that cover the window.
    let corners = js_sys::Float32Array::from([-1f32, -1., 3., -1., -1., 3.].as_slice());
    gl.bind_buffer(Gl::ARRAY_BUFFER, gl.create_buffer().as_ref());
    gl.buffer_data_with_array_buffer_view(Gl::ARRAY_BUFFER, &corners, Gl::STATIC_DRAW);
    let at = gl.get_attrib_location(&program, "at") as u32;
    gl.enable_vertex_attrib_array(at);
    gl.vertex_attrib_pointer_with_i32(at, 2, Gl::FLOAT, false, 0, 0);
    let find = |n: &str| gl.get_uniform_location(&program, n);
    let (size, time, seed, fuel, edge) = (find("size"), find("time"), find("seed"), find("fuel"), find("edge"));
    Some(Stage { canvas, gl, size, time, seed, fuel, edge })
}

/// Show the canvas in the size of the window. False if this browser cannot draw fire.
fn light() -> bool {
    STAGE.with_borrow_mut(|s| {
        if s.as_ref().is_none_or(|s| s.gl.is_context_lost()) {
            *s = build();
        }
        let Some(s) = s else { return false };
        let side = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(800.0).max(1.0);
        let (w, h) = (side(window().inner_width()), side(window().inner_height()));
        // Flames are soft, so fewer points look the same and run well on a phone.
        let fine = (640_000.0 / (w * h)).sqrt().min(1.0);
        s.canvas.set_width((w * fine) as u32);
        s.canvas.set_height((h * fine) as u32);
        s.gl.viewport(0, 0, s.canvas.width() as i32, s.canvas.height() as i32);
        document().body().is_some_and(|b| b.append_child(&s.canvas).is_ok())
    })
}

fn draw(e: &Edge, time: f64, seed: f64, fuel: f64) {
    STAGE.with_borrow(|s| {
        let Some(s) = s else { return };
        s.gl.uniform2f(s.size.as_ref(), s.canvas.width() as f32, s.canvas.height() as f32);
        s.gl.uniform1f(s.time.as_ref(), time as f32);
        s.gl.uniform1f(s.seed.as_ref(), seed as f32);
        s.gl.uniform1f(s.fuel.as_ref(), fuel as f32);
        s.gl.uniform1fv_with_f32_array(s.edge.as_ref(), e);
        s.gl.draw_arrays(Gl::TRIANGLES, 0, 3);
    });
}

fn out() {
    STAGE.with_borrow(|s| {
        if let Some(s) = s {
            s.canvas.remove();
        }
    });
}

/// Burn `old` away from the bottom to the top, and call `end` when it is gone.
async fn burn(old: HtmlElement, ms: f64, fuel: f64, end: impl FnOnce(&HtmlElement)) {
    let turn = TURN.get() + 1;
    TURN.set(turn);
    let lit = light();
    let (from, seed) = (now(), js_sys::Math::random() * 40.0);
    let style = old.style();
    loop {
        let t = now() - from;
        let raw = (t / ms).min(1.0);
        // It catches slowly, then runs.
        let p = raw.powf(1.45);
        let e = edge(p, seed, t / 1000.0);
        let _ = style.set_property("clip-path", &cut(&e));
        if lit {
            draw(&e, t / 1000.0 + seed, seed, fuel * (raw * 7.0).min(1.0));
        }
        if raw >= 1.0 || TURN.get() != turn {
            break;
        }
        frame().await;
    }
    end(&old);
    if TURN.get() == turn {
        out();
    }
}

/// The opening: the mark appears, then the fire uncovers Caius. The page that delivers the
/// interface shows `#splash` before this code has loaded, so nobody waits for the animation.
pub fn open(app: App) {
    let Some(s) = document().get_element_by_id("splash") else { return };
    let splash: HtmlElement = s.unchecked_into();
    let gone = |s: &HtmlElement| {
        s.set_inner_html("");
        let _ = s.style().set_property("display", "none");
        let _ = document().document_element().map(|d| d.set_attribute("data-open", "1"));
    };
    spawn_local(async move {
        if still() {
            splash.set_class_name("fade");
            gloo_timers::future::TimeoutFuture::new(350).await;
            return gone(&splash);
        }
        let shown = splash.get_attribute("data-at").and_then(|a| a.parse::<f64>().ok()).unwrap_or_else(now);
        // The mark needs its time, and the page behind should be there when it is uncovered.
        while now() - shown < 2350.0 || (app.online.get_untracked().is_none() && now() - shown < 6000.0) {
            gloo_timers::future::TimeoutFuture::new(30).await;
        }
        burn(splash, 2300.0, 1.0, gone).await;
    });
}

/// Burn a copy of what is on screen while the next page appears below it. Call it before the change.
pub fn sweep() {
    let doc = document();
    let covered = doc.document_element().is_none_or(|d| !d.has_attribute("data-open"));
    if still() || (covered && doc.get_element_by_id("splash").is_some()) {
        return;
    }
    let Some(shell) = doc.query_selector(".shell").ok().flatten() else { return };
    // A fire that still burns gives way to the new one.
    if let Ok(Some(old)) = doc.query_selector(".ashes") {
        old.remove();
    }
    let Ok(copy) = shell.clone_node_with_deep(true) else { return };
    let copy: HtmlElement = copy.unchecked_into();
    copy.set_class_name(&format!("{} ashes", shell.class_name()));
    let _ = copy.set_attribute("aria-hidden", "true");
    let _ = copy.set_attribute("inert", "");
    // The copy is a picture: nothing in it may load, be found by its id, or keep moving.
    if let Ok(all) = copy.query_selector_all("iframe, video, .toasts, .pop, .scrim, .pull, .modal, .veil, animate") {
        for i in 0..all.length() {
            if let Some(e) = all.get(i) {
                e.unchecked_into::<web_sys::Element>().remove();
            }
        }
    }
    if let Ok(all) = copy.query_selector_all("[id], [data-search]") {
        for i in 0..all.length() {
            if let Some(e) = all.get(i) {
                let e: web_sys::Element = e.unchecked_into();
                // Gradients are found by their id.
                if e.tag_name() != "linearGradient" {
                    let _ = e.remove_attribute("id");
                }
                let _ = e.remove_attribute("data-search");
            }
        }
    }
    let Some(body) = doc.body() else { return };
    if body.append_child(&copy).is_err() {
        return;
    }
    // A copy starts at its top, so each part goes to where the reader was.
    for part in [".main", ".page", ".talk", ".list", ".tabs"] {
        let (Ok(Some(a)), Ok(Some(b))) = (shell.query_selector(part), copy.query_selector(part)) else { continue };
        b.set_scroll_top(a.scroll_top());
        b.set_scroll_left(a.scroll_left());
    }
    spawn_local(burn(copy, 1050.0, 0.86, |c| c.remove()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fire_starts_below_and_ends_above_the_window() {
        for seed in [0.0, 3.7, 39.9] {
            assert!(edge(0.0, seed, 0.0).iter().all(|h| *h < 0.0));
            assert!(edge(1.0, seed, 2.0).iter().all(|h| *h > 1.0));
            let mid = edge(0.5, seed, 1.0);
            assert!(mid.iter().any(|h| (h - mid[0]).abs() > 0.01), "an even edge does not look like fire");
        }
    }
    #[test]
    fn the_old_page_is_cut_along_the_edge() {
        let s = cut(&[0.25; PLACES + 1]);
        assert!(s.starts_with("polygon(0% 0%,100% 0%,100.00% 75.00%,") && s.ends_with(",0.00% 75.00%)"), "{s}");
    }
}
