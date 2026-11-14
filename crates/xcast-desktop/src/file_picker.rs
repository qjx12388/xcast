//! Native file picker extensions not exposed by GPUI's public options.

use gpui::{App, PathPromptOptions};
use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub fn prompt_for_paths_with_hidden_files(
    cx: &App,
    options: PathPromptOptions,
) -> futures::channel::oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    use block::ConcreteBlock;
    use cocoa::{
        appkit::{NSModalResponse, NSOpenPanel},
        base::nil,
        foundation::{NSArray, NSString, NSURL},
    };
    use futures::channel::oneshot;
    use objc::{msg_send, sel, sel_impl};
    use std::{cell::Cell, ffi::CStr, os::unix::ffi::OsStrExt};

    let (done_tx, done_rx) = oneshot::channel();
    cx.foreground_executor()
        .spawn(async move {
            unsafe {
                let panel = NSOpenPanel::openPanel(nil);
                panel.setCanChooseDirectories_(options.directories as _);
                panel.setCanChooseFiles_(options.files as _);
                panel.setAllowsMultipleSelection_(options.multiple as _);
                let _: () = msg_send![panel, setShowsHiddenFiles: cocoa::base::YES];
                let _: () = msg_send![panel, setCanCreateDirectories: cocoa::base::YES];
                panel.setResolvesAliases_(cocoa::base::NO);
                if let Some(prompt) = options.prompt {
                    let prompt = cocoa::foundation::NSString::alloc(nil).init_str(&prompt);
                    let _: () = msg_send![panel, setPrompt: prompt];
                }

                let done_tx = Cell::new(Some(done_tx));
                let block = ConcreteBlock::new(move |response: NSModalResponse| {
                    let result = if response == NSModalResponse::NSModalResponseOk {
                        let urls = panel.URLs();
                        let mut paths = Vec::new();
                        for index in 0..urls.count() {
                            let url = urls.objectAtIndex(index);
                            if url.isFileURL() == cocoa::base::YES {
                                let path: *mut libc::c_char =
                                    msg_send![url, fileSystemRepresentation];
                                if !path.is_null() {
                                    paths.push(PathBuf::from(std::ffi::OsStr::from_bytes(
                                        CStr::from_ptr(path).to_bytes(),
                                    )));
                                }
                            }
                        }
                        Some(paths)
                    } else {
                        None
                    };
                    if let Some(done_tx) = done_tx.take() {
                        let _ = done_tx.send(Ok(result));
                    }
                })
                .copy();
                let _: () = msg_send![panel, beginWithCompletionHandler: block];
            }
        })
        .detach();
    done_rx
}

#[cfg(not(target_os = "macos"))]
pub fn prompt_for_paths_with_hidden_files(
    cx: &App,
    options: PathPromptOptions,
) -> futures::channel::oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(options)
}
