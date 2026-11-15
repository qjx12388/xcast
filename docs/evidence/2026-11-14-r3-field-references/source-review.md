# Independent source review

Reviewed the shared prepared Quicklink renderer, portable and macOS immediate/form execution paths, save-time inert probe, and Linux acceptance harness. The review checked encoding boundaries, reference snapshots, shared arguments/metadata, preflight/context acquisition, failure behavior and platform URL policy.

One issue was found: an oversized Quicklink argument could trigger a macOS clipboard read before a deterministic modifier/size failure. The portable helper could likewise capture a clock before rejecting invalid values. The fix adds `PreparedSnippet::preflight_quicklink` before native reads in both adapters. Focused re-review confirmed count, required/options, modifiers and context-free size checks, with no UUID generation. Tests assert native closures are not invoked for invalid options and oversized arguments. Context-dependent output remains subject to final validation after acquisition.

No other concrete blocking issue was found in that scope. Prepared boundaries retain empty references, avoid argument metadata, preserve snapshots through immediate/form paths, and encode each referenced value once under the documented XCast policy. Portable final opening validates HTTP(S); macOS keeps its existing broader OS-open policy. This source review does not establish native Raycast fidelity or native platform GUI behavior.
