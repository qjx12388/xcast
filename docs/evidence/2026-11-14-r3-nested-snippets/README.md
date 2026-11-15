# Nested snippet acceptance

The final Linux ARM64 release launcher passed isolated GUI acceptance under Xvfb/Openbox. The launcher SHA-256 is `f2c14f6eadbfc223dc06f1db39c3d2e45a2a7b20c6c9d6ff0218c8645175bd31`. Linux tests passed: 131 core, 35 launcher library and 45 launcher binary tests. The macOS suite also passed: 130 core (feature union), 318 desktop, 29 launcher library and 45 launcher binary tests. The macOS development build and Linux release launcher build passed. The `automated/linux-{test,build}.log` and `automated/macos-{test,build}.log` files record those runs. The builds report existing warnings, including future-incompatibility warnings for `block v0.1.6` on macOS and `proc-macro-error2 v2.0.1`.

The CLI snippets commands handle import/export and do not provide a rendering path, so the acceptance uses the launcher GUI, a disposable SQLite profile and a private X11 clipboard. It verifies missing and duplicate references, multilevel and self references, an unsupported child clipboard token, and a cross-boundary token all leave clipboard and usage unchanged. It also verifies required child arguments, literal input and defaults, date and UUID expansion, a resolved snapshot when a child is edited during an open form, the updated child on the next invocation, and preservation of the stored parent template. The screenshots show the missing-reference error, argument form and copy confirmation; clipboard output and database state are asserted by the script.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-nested-snippets/automated:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/nested-snippets-linux.py /target/release/xcast-launcher"' > docs/evidence/2026-11-14-r3-nested-snippets/automated/linux-acceptance.log 2>&1
```

SHA-256 at acceptance:

- `scripts/acceptance/nested-snippets-linux.py`: `af31306200818f6e0536f44f443dab112ee8ba87c76240c6b71b6da9fb373c81`
- `crates/xcast-core/src/arguments.rs`: `94f6d531451b54a8005b1458c132f26490d96fb123c57c44b3e794bf4f9e43fd`
- `crates/xcast-core/src/text_expansion.rs`: `d5a58b5ebfd35f066d2971e3fa5cc863d9795630242bf8949254c186ab8d84e9`
- `crates/xcast-launcher/src/main.rs`: `8b199b4c0e52d70ce943be531d4db296b8b08066fb879227f0363fc9e0688e25`
- `crates/xcast-launcher/src/snippet.rs`: `207d0d6dded422b6eca80ba29459c7048c39db1d31a2a1e1c6d631b839e4e74d`
- `Cargo.lock`: `2d4825a99c3412e95a8e89cbfe1f41ef7ace7d4cd73d4a4610ac3a1218ff1642`
- `automated/linux-acceptance.log`: `bf666e16affe9ffa5d5e42e9aa725940a5115af0d9c1eeb1dc257b6bf34e9de4`
- `automated/launcher.log`: `5b5a14a9c5cc1dca0763c0632b05eafafa8d9ac7ed3fb81c6f223a48ef6402c6`
- `automated/missing-reference.png`: `c65f43cb80b171e5d3197f4881138aa246ff807398c62b198a5fd92fd8e36847`
- `automated/child-arguments.png`: `9f7ca23d85086cad125cc38ac1197021f7beff94003f1106123c5d7e3253817a`
- `automated/dynamic-copied.png`: `436bcfdee25d39d45cd0c4b3ebde0cce872822d2a91285f858d4e56172500c1c`

This run covers Linux ARM64 with software graphics. Wayland, native IME, physical GPUs, native macOS GUI/clipboard and native Windows were not exercised. The Windows validation gate remains open. These assertions describe XCast behavior, not undocumented Raycast behavior; see [reference.md](reference.md) for the public Raycast documentation and its limits.
