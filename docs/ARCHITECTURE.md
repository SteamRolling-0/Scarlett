# Architecture

## Overview

SCARLETT separates photography logic from game-runtime integration. The desktop application must never call game internals directly. It sends typed commands through a local bridge to a plugin/host adapter; the adapter translates only verified capabilities into host-specific operations.

```text
Desktop Studio
    | typed commands / telemetry
Local Bridge
    |
Runtime Adapter ---- Capability Registry
    |
Verified host interface
    |
GTA VI live renderer and world
```

## Crates

- `scarlett-core`: serializable domain types, camera pose and capability identifiers.
- `scarlett-runtime`: runtime identity, capability reporting and adapter contracts.
- `scarlett-camera`: renderer-independent camera movement and math.
- `scarlett-bridge`: versioned message envelope for local communication.
- `scarlett-plugin` (future): host-facing entry point, added only after the target ABI is verified.
- `scarlett-desktop` (future): desktop studio UI, selected after core and protocol stabilize.

## Runtime adapter contract

Every runtime adapter must identify the runtime/version, expose its verified capabilities, and return explicit unsupported/unavailable errors. No adapter may silently emulate a capability it cannot actually perform. Runtime-specific code stays behind the adapter boundary.

## Plugin ABI

The plugin ABI is intentionally **undecided**. Before selecting `cdylib`, an entry-point convention, or FFI types, inspect the initial runtime's official/documented loader contract and verify a minimal plugin can load. Prefer a narrow `extern "C"` boundary with versioned structs only if the host requires it. Keep Rust types and trait objects inside the Rust side of the boundary.

## Security and scope

SCARLETT targets offline/single-player photography. The bridge should bind locally, validate message sizes and protocol versions, and avoid exposing arbitrary memory/native-call primitives. No anti-cheat, DRM, or access-control bypasses are in scope.
