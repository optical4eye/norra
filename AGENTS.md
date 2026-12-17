# Norra development

All local Rust tooling, builds, tests, linting and formatting must run inside Docker. Never install or use Rust tooling on the host. Native GitHub Actions runners are allowed for CI and release builds.

Follow the phase order in plan.md. Confirm the new Overview design before starting Phase 2.

Use the latest stable versions of direct dependencies compatible with the
pinned Rust toolchain. Pin the selected versions and commit Cargo.lock.
