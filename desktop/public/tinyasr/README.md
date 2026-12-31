# TinyASR engine (WebAssembly)

Prebuilt from <https://github.com/dkaraush/tinyasr> (`web/`), commit
`c2e03f26442ab2e4b9e14c3919a85eede2f86d84`, Apache-2.0 (see `LICENSE` here).

| file | what |
| --- | --- |
| `tinyasr.wasm` | the engine, wasm32 + SIMD128, one thread |
| `tinyasr-relaxed.wasm` | the same with relaxed SIMD, used where the browser has it (same results) |
| `worklet.js` | microphone to 16 kHz mono, ported from the library's `openMic`; ours, not upstream's |

The multithreaded builds are left out on purpose: they need cross-origin
isolation and a shared-memory page, and the settings test does not warrant a
header change.

The *models* are not here. They are downloaded by the person, per language, from
<https://huggingface.co/TelegramMessenger/TinyASR> (`models/`) — see
`src/ui/voice/local.ts`. To refresh the engine, copy the two `.wasm` files from
the upstream `web/` directory and update the commit above.
