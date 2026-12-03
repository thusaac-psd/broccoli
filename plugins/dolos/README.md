# dolos: code similarity check

Finds contestants whose code for a problem looks alike, even after renaming,
reformatting and added comments, and lists the pairs for staff to review. The
staff guide is `website/docs/running-contests/similarity-check.md`.

The engine is a Rust port of [Dolos](https://dolos.ugent.be) (MIT, Ghent
University). It tokenizes each submission with tree-sitter, fingerprints the
token stream with k-gram winnowing, and scores every pair of contestants by the
share of fingerprints they have in common. Everything runs inside the server, so
code never leaves the venue's network. Results are flags for a human: nothing
here changes a verdict or a score.

The port follows Dolos's method but is not byte-identical to it, so a similarity
can differ from the Dolos CLI by a few points. Grammars: C and C++ (one
grammar), Go, Java, JavaScript, Python and Rust. Other languages are compared as
plain text.

## Layout

| Path            | What                                                        |
| --------------- | ----------------------------------------------------------- |
| `src/engine/`   | Tokenizer, winnowing, pair scoring, fragments, groups       |
| `src/jobs.rs`   | The check queue, run on timers one problem at a time        |
| `src/store.rs`  | Pair list, pair detail, groups and reviews                  |
| `frontend/`     | Similarity page, compare view and the contest admin entries |
| `e2e/`          | Host-side tests against a real server                       |
| `wasi-sysroot/` | Minimal libc headers for compiling the grammars to WASM     |

## Build

```bash
just build-plugin plugins/dolos --install
```

The tree-sitter grammars are C, so building for `wasm32-wasip1` needs a clang
that can target WebAssembly. Linux distributions' clang can; Apple's Xcode clang
can't. On macOS install LLVM and point cc at it:

```bash
brew install llvm
export CC_wasm32_wasip1="$(brew --prefix llvm)/bin/clang"
export AR_wasm32_wasip1="$(brew --prefix llvm)/bin/llvm-ar"
```

`.cargo/config.toml` sets `WASI_SYSROOT` to `wasi-sysroot/`, whose headers
declare the few libc functions the grammars call. Rust's bundled wasi-libc
defines them at link time.
