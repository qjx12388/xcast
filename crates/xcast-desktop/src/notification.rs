use gpui::{
    div, prelude::*, px, rgb, App, Bounds, Context, Render, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};
use serde_json::{json, Value};
use std::sync::mpsc::Sender;

pub struct Notification {
    pub event: Value,
    pub control: Option<Sender<Value>>,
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
            |_, cx| cx.new(|_| Self { event, control }),
        )
    }
}

impl Render for Notification {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_hud = self.event["type"] == "hud";
        let title = self.event["title"].as_str().unwrap_or_default().to_owned();
        let message = self.event["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let accent = match self.event["style"].as_str() {
            Some("FAILURE" | "failure") => 0xff7474,
            Some("ANIMATED" | "animated") => 0x8db5ff,
            _ => 0x72d39b,
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_color(rgb(accent)).child(title));
        if !message.is_empty() {
            body = body.child(div().text_color(rgb(0xc8cbd2)).child(message));
        }
        if !is_hud {
            let mut actions = div().flex().gap_2();
            for slot in ["primary", "secondary"] {
                if let Some(label) = self.event[format!("{slot}Action")]["title"].as_str() {
                    let id = self.event["id"].as_str().unwrap_or_default().to_owned();
                    actions = actions.child(
                        div().px_2().py_1().rounded_md().bg(rgb(0x343b49)).text_color(rgb(0xf2f4f8)).child(label.to_owned())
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
            .size_full()
            .px_4()
            .py_3()
            .bg(rgb(0x20232c))
            .rounded_lg()
            .child(body)
    }
}
