# pyronyx, patched for Eternal Client

pyronyx 0.5.1+1.4.363 (MIT, https://github.com/unschlagbar/pyronyx), as
published on crates.io, used through `[patch.crates-io]` in the workspace's
`Cargo.toml`.

Eternal's change is in `src/loader.rs`: `load_icd` opens a Vulkan driver
(ICD) library directly and makes it the entry point in place of the loader,
and the entry point became replaceable for that. The game falls back to its
bundled Mesa drivers this way where the system has no working Vulkan driver:
the Windows loader ignores `VK_DRIVER_FILES` in elevated processes, and every
process in Windows Sandbox is elevated.
