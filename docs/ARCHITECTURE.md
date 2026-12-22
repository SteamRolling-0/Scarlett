# Architecture

## Overview

SCARLETT separates photography logic from game-runtime integration. The desktop application sends typed commands through a local bridge to a host adapter; the adapter translates only verified capabilities into host-specific operations.

    Desktop Studio
        | typed commands / telemetry
    Local Bridge
        |
    Runtime Adapter ---- Capability Registry
        |
    Verified host interface
        |
    GTA VI live renderer and world

## Crates

- scarlett-core: serializable domain types, camera pose and capability identifiers.
- scarlett-runtime: runtime identity, capability reporting and adapter contracts.
- scarlett-camera: renderer-independent camera movement and math.
- scarlett-bridge: versioned message envelope for local communication.
- scarlett-plugin-vicehook: initial Rust plugin host adapter.
- future adapters: one crate per independent host ABI, such as VISE or modsdk.
- scarlett-desktop: planned desktop studio UI.

## Runtime adapter contract

Every runtime adapter identifies the runtime/version, exposes its verified capabilities, and returns explicit unsupported/unavailable errors. No adapter may silently emulate a capability it cannot perform. Runtime-specific code stays behind the adapter boundary.

## Plugin ABI

The initial plugin uses ViceHook's first-party Rust crate and builds as a Windows x64 cdylib renamed to .asi. Other hosts have different plugin ABIs and will receive separate Rust adapters. Do not pass Rust trait objects or Rust-owned types across host ABI boundaries.

## Camera lifecycle

The freecam must own a clear lifecycle: capture the prior camera state, create and activate the detached camera, update its pose and streaming focus, then restore the previous state and release the camera on disable or unload. This lifecycle is not implemented yet; it is the next in-game engineering milestone.

## Security and scope

SCARLETT targets offline/single-player photography. The bridge should bind locally, validate message sizes and protocol versions, and avoid exposing arbitrary memory/native-call primitives. No anti-cheat, DRM or access-control bypasses are in scope.
