# Contributing to Telpora

Thank you for your interest in contributing to Telpora.

## Standards

1. **Naming Conventions**
   - Prefer concise single-word names for folders, crates, modules, and routes wherever practical.
   - Use lowercase `snake_case` for Rust and SQL files, and lowercase `kebab-case` for frontend and documentation files.
2. **UI Architecture**
   - Frontend packages use Tailwind CSS v4, shadcn/ui backed by Base UI (`@base-ui/react`), and Phosphor Icons (`@phosphor-icons/react`). Do not add `@radix-ui/*`, `lucide-react`, or other icon libraries.
   - Brand assets live in `docs/brand/`; follow `docs/brand/README.md` and never redraw or recolor the mark.
3. **Crate Boundaries**
   - `crates/protocol` has zero internal dependencies.
   - `crates/edge` and `crates/client` depend only on `crates/protocol`.
4. **Verification**
   - Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `./scripts/check.sh` before opening a pull request.

## Contributor License Agreement (CLA)

Telpora is open-source under **AGPL-3.0** and also powers commercial hosted offerings. By submitting a pull request, you grant Telpora a perpetual, worldwide, non-exclusive, royalty-free license to use, modify, sublicense, and distribute your contribution under AGPL-3.0 and commercial licenses.
