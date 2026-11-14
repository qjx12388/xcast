# Linux symbol coverage acceptance

The final optimized Linux ARM64 launcher passed the complete X11 acceptance script. Its SHA-256 is `28b2b79cf6fb386492e2449b6982b98d6ee2ac30aa8ea8159a151871fa605ce9`. The host launcher test suite passed 29 library tests and 31 binary tests, and the host development and Linux optimized builds passed.

The native interaction run exercised named Greek and punctuation queries, including β, ς, ϑ, ά, —, 、, ؛ and the observed aliases solidus, commercial at and reverse solidus. It verified ordinary and Unicode clipboard copies, usage identities, and pin and custom-keyword identity. The period result is captured in `linux.png`; the complete passing output is in `linux.txt`. The separate reference probe covers 100 observed exact named queries.

This run used an ARM64 Docker environment with virtual X11, software Vulkan, Noto Color Emoji and Noto CJK. It does not establish behavior on physical Linux hardware, Wayland, Windows, or a real input method. The `linux-intermediate` artifacts were produced by an earlier binary (SHA-256 `3cc4ecfd557fc9885758039b3c56901dea5e0857df8a667ae117ce3845e8cd8f`) and are retained only as intermediate evidence.
