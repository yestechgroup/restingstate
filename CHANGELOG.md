# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.1] - unreleased

### Added
- `xstate-core`: `TypedGuard` / `GuardFailure` — guards with end-to-end
  typed context, event, and error (optional erasure into the registry via
  `TypedGuard::erased()`); additive, non-breaking
- npm package now ships a README (rendered on npmjs.com) via `scripts/npm-README.md`
- `restingstate` umbrella crate (workspace root): re-exports all seven public
  crates plus a `prelude` module — the one-name dependency for downstreams

### Changed
- npm identity renamed `@yestechgroup/wasm` → **`restingstate`** (unscoped;
  `@yestechgroup/wasm@0.2.0` unpublished) — `npm install restingstate`
- Version alignment: npm and crates.io releases now share the workspace version;
  `v0.2.1` is the first release tag containing both
- Dependencies updated to latest: oxc 0.77 → 0.161 (parser ported to the new
  AST: `ExportDeclaration`, `ArrowFunctionBody`, `BindingPattern` enum,
  `JSStr` literals, `Static*` property keys), syn 2 → 3, criterion 0.5 → 0.8,
  napi/napi-derive 2 → 3, plus all semver-compatible lockfile updates; npm
  xstate 5.33.4, typescript 7; CI actions bumped to current majors
- Dependencies refreshed again: oxc 0.161 → 0.162, napi 3.17 / napi-derive 3.8,
  serde_json 1.0.157, tokio 1.54.2 and other semver-compatible lockfile
  updates; npm xstate 5.33.5
- **MSRV raised 1.97 → 1.98** (required by oxc 0.161+); toolchain pinned to 1.100.1
- **`xstate-core` renamed to `restingstate-core`** (crate, lib `restingstate_core`,
  directory `crates/restingstate-core`): the `xstate-core` name on crates.io was
  taken by an unrelated project, so it could never be published under that name.
  Downstreams: `use xstate_core::…` → `use restingstate_core::…` (or use the
  `restingstate` umbrella crate, which re-exports it)

## [0.2.0] - unreleased

### Added

- JS guard/action callbacks in WASM receive real JS objects (serde-wasm-bindgen
  `json_compatible` serialization); guard/action exceptions surface via
  `console.error` instead of failing silently (#25)
- Registry-aware construction: `MachineLogic::new_with_registries`,
  `ActorSystem::spawn_with_registries` (Tokio) and native-backend registry
  support; `xstate.send_to`/`send_parent`/`spawn` builtins compose with
  registry dispatch (#25)
- Event/context-driven `assign`: `assign(({ context, event }) => ...)` arrow
  updaters are lowered by the parser into a serializable `{"$assign_ops": [...]}`
  IR envelope (set/add/sub, dotted paths, defaults) and applied by the
  interpreter; static assigns stay byte-identical (#25)
- Versioned persisted snapshots `{value, context, history?, entry_times?, version}`
  with restore across Interpreter, Tokio, WASM and NAPI boundaries;
  after-deadlines are preserved across restore (#25)
- Invoke parent/child in the sync native backend: auto-spawn on entering invoke
  states, `done.invoke.{id}` forwarding, `error.platform.{id}` on rejected
  children, stop cascade; WASM `registerMachine`/`childrenOf`/`status: "done"`
  (#25)
- ADR `docs/runtime-paths.md`: the Interpreter is the supported runtime for
  advanced semantics and plugin work; codegen / `xstate!` is scoped to flat
  FSMs (#25)

### Added (release engineering, #32)

- Tag-driven release pipeline (`.github/workflows/release.yml`): wasm-pack npm
  assembly via `scripts/assemble-npm.mjs` (`restingstate`), ordered
  crates.io publishes (ir → core → parser → backend-native → actor → codegen →
  macro), and a GitHub Release with tarball, wasm sizes and compatibility
  summary
