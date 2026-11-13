use gpui::{
    div, prelude::*, px, App, Bounds, Context, Render, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};
use serde_json::{json, Value};
use std::sync::mpsc::Sender;

pub fn shortcut_slot(key: &gpui::Keystroke) -> Option<&'static str> {
    if !key.modifiers.platform
        || key.modifiers.control
        || key.modifiers.alt
        || key.modifiers.function
    {
        return None;
    }
    // macOS GPUI translates shifted digits to punctuation and clears Shift.
    match key.key.as_str() {
        "1" if key.modifiers.shift => Some("primary"),
        "2" if key.modifiers.shift => Some("secondary"),
        "!" => Some("primary"),
        "@" => Some("secondary"),
        _ => None,
    }
}

pub struct Notification {
    pub event: Value,
    pub control: Option<Sender<Value>>,
    focus: gpui::FocusHandle,
}

impl Notification {
    pub fn open(
        event: Value,
        control: Option<Sender<Value>>,
        cx: &mut App,
    ) -> anyhow::Result<WindowHandle<Self>> {
        let display = cx.displays().into_iter().next();
        let screen = display.as_ref().map(|display| display.bounds());
        let width = px(360.);
        let height = px(118.);
        let origin = screen.map_or(gpui::point(px(80.), px(80.)), |bounds| {
            gpui::point(
                bounds.origin.x + bounds.size.width - width - px(24.),
                bounds.origin.y + px(48.),
            )
        });
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin,
                    size: gpui::size(width, height),
                })),
                titlebar: None,
                focus: false,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    window.set_window_title("XCast Notification");
                    super::accessibility::prepare_notification();
                    let focus = cx.focus_handle();
                    focus.focus(window);
                    Self {
                        event,
                        control,
                        focus,
                    }
                })
            },
        )
    }

    fn action(&self, slot: &str) {
        if self.event[format!("{slot}Action")]["title"].is_string() {
            if let Some(control) = &self.control {
                let _ = control
                    .send(json!({"type":"toast_action", "toast_id":self.event["id"], "slot":slot}));
            }
        }
    }

    pub fn accessibility_event(&self, event: &Value) {
        if event["scene"] == format!("notification:{}", self.event["id"])
            && event["action"] == "press"
        {
            self.action(event["id"].as_str().unwrap_or(""));
        }
    }
}

impl Render for Notification {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = super::theme::palette(cx);
        let is_hud = self.event["type"] == "hud";
        let title = self.event["title"].as_str().unwrap_or_default().to_owned();
        let message = self.event["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let scene = format!("notification:{}", self.event["id"]);
        let mut nodes = vec![
            json!({"id":"message", "scene":scene, "role":"AXStaticText", "label":format!("{title}. {message}")}),
        ];
        for slot in ["primary", "secondary"] {
            if let Some(label) = self.event[format!("{slot}Action")]["title"].as_str() {
                nodes.push(json!({"id":slot, "scene":scene, "role":"AXButton", "label":label, "press":true}));
            }
        }
        super::accessibility::publish(
            json!({"window":"XCast Notification", "nodes":nodes, "focus":"message", "status":format!("{title}. {message}")}),
        );
        let accent = match self.event["style"].as_str() {
            Some("FAILURE" | "failure") => colors.danger,
            Some("ANIMATED" | "animated") => colors.link,
            _ => colors.text,
        };
        let mut body = div()
            .relative()
            .child(super::accessibility::window_frame(
                "XCast Notification",
                "message",
            ))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_color(accent).child(title));
        if !message.is_empty() {
            body = body.child(div().text_color(colors.secondary).child(message));
        }
        if !is_hud {
            let mut actions = div().flex().gap_2();
            for slot in ["primary", "secondary"] {
                if let Some(label) = self.event[format!("{slot}Action")]["title"].as_str() {
                    let id = self.event["id"].as_str().unwrap_or_default().to_owned();
                    actions = actions.child(
                        div().relative().child(super::accessibility::window_frame("XCast Notification", slot)).px_2().py_1().rounded_md().bg(colors.surface).text_color(colors.text).child(label.to_owned())
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, _| {
                                if this.event["id"] == id {
                                    if let Some(control) = &this.control {
                                        let _ = control.send(json!({"type":"toast_action", "toast_id":id, "slot":slot}));
                                    }
                                }
                            }))
                    );
                }
            }
            body = body.child(actions);
        }
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, _| {
                if event.keystroke.modifiers.control && event.keystroke.modifiers.alt {
                    return;
                }
                if let Some(slot) = shortcut_slot(&event.keystroke) {
                    this.action(slot);
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => window.remove_window(),
                    "enter" => this.action("primary"),
                    _ => {}
                }
            }))
            .size_full()
            .px_4()
            .py_3()
            .bg(colors.background)
            .rounded_lg()
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_shortcuts_accept_native_shifted_digits_and_reserve_voiceover() {
        for (key, expected) in [
            ("cmd-shift-1", Some("primary")),
            ("cmd-!", Some("primary")),
            ("cmd-shift-2", Some("secondary")),
            ("cmd-@", Some("secondary")),
            ("cmd-1", None),
            ("!", None),
            ("cmd-ctrl-alt-!", None),
        ] {
            assert_eq!(
                shortcut_slot(&gpui::Keystroke::parse(key).unwrap()),
                expected,
                "{key}"
            );
        }
    }
}
