# Runtime compatibility

## Policy

VODKA is the initial development/test environment, not a hard-coded dependency or the definition of SCARLETT compatibility. Shared logic remains runtime-independent; each host integration is isolated behind an adapter.

A runtime is not considered supported merely because it can launch the game. SCARLETT compatibility requires evidence for the plugin loading mechanism, ABI, lifecycle, required camera operations and actual in-game validation.

## Status vocabulary

- **Supported:** SCARLETT has a documented adapter and repeatable end-to-end test on that runtime.
- **Experimental:** the adapter loads, but feature coverage or stability is incomplete.
- **Unverified:** the host interface is documented or plausible, but SCARLETT has not been tested there.
- **Unsupported:** a known technical blocker prevents integration.

## Candidate adapters

| Host interface | Potential layer coverage | SCARLETT status |
|---|---|---|
| ViceHook Rust plugin SDK | VODKA, LarpCity/Larp forks and VIctory-family runners, with coverage varying by runner | Initial adapter target; not yet tested in-game |
| VISE plugin ABI | VISE documents a broad set of Windows compatibility layers and a separate plugin ABI | Future independent adapter; unverified |
| modsdk C ABI | Darner, LarpCity and VODKA | Future adapter; VODKA support in the current SDK release is marked not yet played in-game |

## Verification checklist

For each runtime, record:

1. Official repository/documentation and exact revision.
2. Supported plugin/mod loading mechanism.
3. Required language, binary format, architecture and ABI.
4. Plugin lifecycle and threading requirements.
5. Available camera/world APIs and their semantics.
6. Communication options and permissions.
7. Game build/runtime version tested.
8. Reproducible load, detached-camera movement, streaming-focus and cleanup results.

## Current evidence

- ViceHook's compatibility document names VODKA, LarpCity/Larp forks and VIctory-family runners. It reports actual VODKA and VIctory-NVIDIA runs for its own releases. This does not mean SCARLETT has been tested on those runners.
- ViceHook provides a first-party Rust plugin crate and documents building .asi plugins directly with Cargo.
- VISE documents its own plugin ABI and support across a wider set of runners. A VISE adapter must use that ABI; it cannot be assumed to load a ViceHook Rust plugin.
- modsdk documents a stable C ABI and VODKA, LarpCity and Darner host identifiers, but its current README marks VODKA support as not yet played in-game.

See docs/RUNTIME-RESEARCH.md for links and implementation notes.
