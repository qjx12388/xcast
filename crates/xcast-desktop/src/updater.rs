//! Sparkle owns download verification, atomic installation, scheduling and relaunch.
use anyhow::{bail, ensure, Result};
use cocoa::{
    base::{id, nil, NO, YES},
    foundation::NSString,
};
use objc::{class, msg_send, sel, sel_impl};
use std::cell::Cell;

thread_local! {
    // Retained for the application lifetime; all calls are on AppKit's main thread.
    static CONTROLLER: Cell<id> = const { Cell::new(nil) };
}

pub fn start() -> Result<()> {
    unsafe {
        let bundle: id = msg_send![class!(NSBundle), mainBundle];
        let key = NSString::alloc(nil).init_str("SUFeedURL");
        let feed: id = msg_send![bundle, objectForInfoDictionaryKey: key];
        let _: () = msg_send![key, release];
        if feed == nil {
            return Ok(());
        }
        let path: id = msg_send![bundle, privateFrameworksPath];
        let name = NSString::alloc(nil).init_str("Sparkle.framework");
        let path: id = msg_send![path, stringByAppendingPathComponent: name];
        let _: () = msg_send![name, release];
        let framework: id = msg_send![class!(NSBundle), bundleWithPath: path];
        ensure!(framework != nil, "Bundled Sparkle framework is missing");
        let loaded: cocoa::base::BOOL = msg_send![framework, load];
        ensure!(loaded == YES, "Could not load bundled Sparkle framework");
        let class = objc::runtime::Class::get("SPUStandardUpdaterController")
            .ok_or_else(|| anyhow::anyhow!("Sparkle controller is unavailable"))?;
        let controller: id = msg_send![class, alloc];
        let controller: id = msg_send![controller, initWithStartingUpdater: NO updaterDelegate: nil userDriverDelegate: nil];
        ensure!(controller != nil, "Could not create Sparkle updater");
        let updater: id = msg_send![controller, updater];
        let mut error: id = nil;
        let started: cocoa::base::BOOL = msg_send![updater, startUpdater: &mut error];
        if started != YES {
            let _: () = msg_send![controller, release];
            bail!("Sparkle could not start; check bundle update configuration");
        }
        CONTROLLER.with(|slot| slot.set(controller));
    }
    Ok(())
}

pub fn settings() -> Result<()> {
    CONTROLLER.with(|slot| unsafe {
        let controller = slot.get();
        ensure!(controller != nil, "Updates are not configured in this development bundle. See docs/automatic-updates.md.");
        let updater: id = msg_send![controller, updater];
        let enabled: cocoa::base::BOOL = msg_send![updater, automaticallyChecksForUpdates];
        let alert: id = msg_send![class!(NSAlert), new];
        let title = NSString::alloc(nil).init_str(&crate::i18n::text("Automatic Updates"));
        let _: () = msg_send![alert, setMessageText: title];
        let _: () = msg_send![title, release];
        let info = NSString::alloc(nil).init_str(&crate::i18n::text("Signed updates are checked daily. Enabling automatic updates also allows background download and installation when XCast quits. Your local data is kept. No account is required."));
        let _: () = msg_send![alert, setInformativeText: info];
        let _: () = msg_send![info, release];
        for text in ["Check for Updates", if enabled == YES { "Disable Automatic Updates" } else { "Enable Automatic Updates" }, "Cancel"] {
            let text = NSString::alloc(nil).init_str(&crate::i18n::text(text));
            let _: id = msg_send![alert, addButtonWithTitle: text];
            let _: () = msg_send![text, release];
        }
        let response: isize = msg_send![alert, runModal];
        let _: () = msg_send![alert, release];
        if response == 1000 {
            let ready: cocoa::base::BOOL = msg_send![updater, canCheckForUpdates];
            ensure!(ready == YES, "An update check is already in progress");
            let _: () = msg_send![controller, checkForUpdates: nil];
        } else if response == 1001 {
            let value = if enabled == YES { NO } else { YES };
            let _: () = msg_send![updater, setAutomaticallyDownloadsUpdates: value];
            let _: () = msg_send![updater, setAutomaticallyChecksForUpdates: value];
        }
        Ok(())
    })
}
