# Runtime compatibility

## Policy

VODKA is the initial development/test environment, not a hard-coded dependency or the definition of SCARLETT compatibility. The architecture must permit additional compatible runtimes through independent adapters.

A runtime is not considered supported merely because it can launch the game. Compatibility requires evidence for the plugin loading mechanism, ABI, lifecycle, required native interfaces, and actual in-game validation.

## Status vocabulary

- **Supported:** documented interface and repeatable end-to-end test.
- **Experimental:** implementation exists, but coverage or stability is incomplete.
- **Unverified:** plausible target; interface or behavior has not been confirmed.
- **Unsupported:** known technical blocker or no usable interface.

## Verification checklist

For each runtime, record:

1. Official repository/documentation and exact revision.
2. Supported plugin/mod loading mechanism.
3. Required language, binary format, architecture and ABI.
4. Plugin lifecycle and threading requirements.
5. Available camera/world APIs and their semantics.
6. Communication options and permissions.
7. Game build/runtime version tested.
8. Reproducible load, camera movement and cleanup results.

## Initial target

VODKA: **Unverified** until its current extension interface and loader contract have been inspected and a minimal plugin has been tested. Other community runtimes remain unverified until individually researched and tested.
