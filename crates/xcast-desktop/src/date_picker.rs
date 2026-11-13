//! Native macOS date picker used by extension Form.DatePicker fields.

use anyhow::Result;
use gpui::App;

#[cfg(target_os = "macos")]
pub fn prompt_for_date(
    cx: &App,
    date_only: bool,
    initial_ms: Option<i64>,
    min_ms: Option<i64>,
    max_ms: Option<i64>,
) -> futures::channel::oneshot::Receiver<Result<Option<i64>>> {
    use cocoa::{
        appkit::NSModalResponse,
        base::nil,
        foundation::{NSPoint, NSRect, NSSize, NSString},
    };
    use futures::channel::oneshot;
    use objc::{class, msg_send, sel, sel_impl};

    let (done_tx, done_rx) = oneshot::channel();
    cx.foreground_executor().spawn(async move {
        unsafe {
            let alert: cocoa::base::id = msg_send![class!(NSAlert), new];
            let title = NSString::alloc(nil).init_str(&crate::i18n::text(if date_only { "Choose Date" } else { "Choose Date and Time" }));
            let _: () = msg_send![alert, setMessageText: title];
            let _: () = msg_send![alert, addButtonWithTitle: NSString::alloc(nil).init_str(&crate::i18n::text("Choose"))];
            let _: () = msg_send![alert, addButtonWithTitle: NSString::alloc(nil).init_str(&crate::i18n::text("Cancel"))];
            let picker: cocoa::base::id = msg_send![class!(NSDatePicker), alloc];
            let picker: cocoa::base::id = msg_send![picker, initWithFrame: NSRect { origin: NSPoint { x: 0., y: 176. }, size: NSSize { width: 320., height: 24. } }];
            let calendar: cocoa::base::id = msg_send![class!(NSDatePicker), alloc];
            let calendar: cocoa::base::id = msg_send![calendar, initWithFrame: NSRect { origin: NSPoint { x: 0., y: 0. }, size: NSSize { width: 320., height: 168. } }];
            // AppKit's flags are calendar component masks, not bit positions:
            // year/month/day is 0x00e0 and hour/minute/second is 0x000e.
            let elements: usize = if date_only { 0x00e0 } else { 0x00e0 | 0x000e };
            let _: () = msg_send![picker, setDatePickerElements: elements];
            let _: () = msg_send![picker, setDatePickerStyle: 0usize];
            let _: () = msg_send![picker, setBezeled: true];
            let _: () = msg_send![calendar, setDatePickerElements: 0x00e0usize];
            let _: () = msg_send![calendar, setDatePickerStyle: 1usize];
            if let Some(ms) = initial_ms {
                let date: cocoa::base::id = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: ms as f64 / 1000.0];
                let _: () = msg_send![picker, setDateValue: date];
            }
            if let Some(ms) = min_ms {
                let date: cocoa::base::id = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: ms as f64 / 1000.0];
                let _: () = msg_send![picker, setMinDate: date];
                let _: () = msg_send![calendar, setMinDate: date];
            }
            if let Some(ms) = max_ms {
                let date: cocoa::base::id = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: ms as f64 / 1000.0];
                let _: () = msg_send![picker, setMaxDate: date];
                let _: () = msg_send![calendar, setMaxDate: date];
            }
            let _: () = msg_send![calendar, bind: NSString::alloc(nil).init_str("value") toObject: picker withKeyPath: NSString::alloc(nil).init_str("dateValue") options: nil];
            let accessory: cocoa::base::id = msg_send![class!(NSView), alloc];
            let accessory: cocoa::base::id = msg_send![accessory, initWithFrame: NSRect { origin: NSPoint { x: 0., y: 0. }, size: NSSize { width: 320., height: 200. } }];
            let _: () = msg_send![accessory, addSubview: calendar];
            let _: () = msg_send![accessory, addSubview: picker];
            let _: () = msg_send![alert, setAccessoryView: accessory];
            let window: cocoa::base::id = msg_send![alert, window];
            let _: bool = msg_send![window, makeFirstResponder: picker];
            let response: NSModalResponse = msg_send![alert, runModal];
            // NSAlertFirstButtonReturn is 1000; cocoa exposes only the generic
            // OK/Cancel response variants, so compare the documented raw value.
            let value = if response as i64 == 1000 {
                let date: cocoa::base::id = msg_send![picker, dateValue];
                let seconds: f64 = msg_send![date, timeIntervalSince1970];
                Some((seconds * 1000.0).round() as i64)
            } else { None };
            let _: () = msg_send![calendar, unbind: NSString::alloc(nil).init_str("value")];
            let _ = done_tx.send(Ok(value));
        }
    }).detach();
    done_rx
}

#[cfg(not(target_os = "macos"))]
pub fn prompt_for_date(
    _cx: &App,
    _date_only: bool,
    _initial_ms: Option<i64>,
    _min_ms: Option<i64>,
    _max_ms: Option<i64>,
) -> futures::channel::oneshot::Receiver<Result<Option<i64>>> {
    let (tx, rx) = futures::channel::oneshot::channel();
    let _ = tx.send(Ok(None));
    rx
}
