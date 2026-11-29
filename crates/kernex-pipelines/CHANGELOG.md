# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.14.3](https://github.com/kernex-dev/kernex/compare/v0.14.2...v0.14.3) - 2026-11-29

### Other

- describe pipelines, memory and providers as the code ships them ([#156](https://github.com/kernex-dev/kernex/pull/156))

## [0.12.0](https://github.com/kernex-dev/kernex/compare/v0.11.0...v0.12.0) - 2026-11-25

### Other

- declare Rust 1.86 as the minimum and check it in CI

## [0.6.2](https://github.com/kernex-dev/kernex/compare/v0.6.1...v0.6.2) - 2026-05-11

### Other

- swap toml for basic-toml to drop toml_edit from the workspace

## [0.6.0](https://github.com/kernex-dev/kernex/compare/v0.5.0...v0.6.0) - 2026-05-10

### Other

- *(workspace)* relocate inner attributes above crate doc blocks; tighten kernex-presets forward-compat
- rewrite workspace-profile-baseline SDD as a static change record
- *(deps)* drop unused dependencies flagged by cargo-machete
