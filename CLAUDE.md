# CLAUDE.md — WormCache/

@MULTI_NODE.md

This is a **submodule** of the QFlex simulator. The parent repo lives at `..`; its [CLAUDE.md](../CLAUDE.md) explains the four-phase pipeline, sampling vocabulary (population / sample / sampling unit), and `ExperimentContext`. Read it for context; this file only describes what's specific to *WormCache/*.

## What this submodule is

A **Rust QEMU plugin** (`libworm_cache.so`, cdylib) that models long-term microarchitectural state — caches, TLBs, branch predictor — during the **functional warming phase**. On savevm events, it serialises that warm state to disk; those checkpoints are later read by [Flexus](../flexus/) at the start of the timing phase so long-lived µarch state survives the QEMU swap.

It is loaded by [fw-qemu](../fw-qemu/) (the "fast" QEMU) via the standard QEMU `-plugin` flag during phases 2–3. It is **not** loaded into the timing QEMU and is **not** part of Flexus.

## Role in QFlex

```
fw-qemu  --plugin lib/libworm_cache.so,...   →  warms cache/TLB/BP
                                                  →  emits per-sampling-unit checkpoints
                                                  →  ingested into flexus_configuration.json
                                                  →  loaded by Flexus in the timing phase
```

WormCache captures the **long-term** state. Per-sampling-unit short-term state (pipeline, store buffers) is warmed separately by Flexus during the per-unit "detailed warming" prefix.

## Layout

| Path | Purpose |
|---|---|
| `src/lib.rs` | Plugin entry points: `qemu_plugin_version`, `vcpu_tb_trans`, `savevm_cb`, `init_plugin` FFI stubs. |
| `src/parameter.rs` | Compile-time constants (`CORE_COUNT`, cache/TLB dimensions, feature flags). **Regenerated per experiment** by [../commands/jinja_loaders/](../commands/jinja_loaders/) from `templates/parameter.rs.j2` before each rebuild — the checked-in file is just a template default. |
| `src/plugin/` | Wrappers around QEMU's plugin C API (per-core instrumentation, TB translation hooks, the `QEMUPlugin` trait). |
| `src/components/` | Functional models: `cache_hierarchy/` (LRU L1d/L1i/L2/shared, MSI w/ directory), `bp/` (branch predictor), `wfi/`, `touch_once/`, `trace/`, `instruction_frequency/`, `page_walk_logger/`. |
| `src/checkpoint/` | Serialisation of warm state to JSON (caches, TLB entries, directory state, frontend state, vtime per core). Also produces a `checkpoint_conversion` binary the parent uses to fold these into Flexus configuration. |
| `src/mode/` | The plugin modes: `normal`, `warm` (periodic FW snapshots: init_threshold/interval/count), `pure_fill` and `communication`. |
| `src/qemu_api.rs` | bindgen wrappers around fw-qemu's `include/qemu/qemu-plugin.h`; the PDES externs at its end are hand-added and must be kept after a regeneration. |
| `src/arch/` | Arch-specific logic. **aarch64 only currently.** |
| `plugin_helper/` | Cargo workspace member; helpers for plugin registration and IPC. |
| `Cargo.toml` | Rust 2024 edition. Key deps: `serde_json`, `dashmap` (concurrent per-core state), `bitvec`, `zstd` (checkpoint compression), `perf-event`, `hdrhistogram`. |
| `tests/`, `benches/`, `misc/` | Test fixtures, benchmarks, helpers. |
| `qemu-plugin.h` | A symlink — see "stale path" gotcha below. |

## Build

`cargo build --release` (the parent Makefile does this). Output:
- `libworm_cache.so` (cdylib + rlib) — the actual plugin.
- `checkpoint_conversion` binary — used in result aggregation.

The parent's `set_up_folders()` in [../commands/config.py](../commands/config.py) copies the `WormCache/` directory into the per-experiment `lib/`, and `libworm_cache.so` is loaded from there.

Release profile keeps debug symbols (`debug = true` in Cargo.toml's `profile.release`).

## Public interface to the rest of QFlex

### How fw-qemu loads it

Loaded as a standard QEMU plugin from QFlex's run scripts:

```
-plugin lib/libworm_cache.so,mode={normal|warm|ff},init_threshold=N,interval=N,count=N,prefix="...",init_index=N,no_qemu_snapshot=bool,snapshot_format={zstd|incremental|incremental_first_base}
```

Args are parsed from the plugin arg string (key=value, comma-separated) — see `src/plugin/`.

### Modes

The `mode=...` string is consumed in two places:

- **`src/mode/mod.rs`** — selects the periodic-snapshot driver behaviour:
  - `normal` (default) — no periodic snapshots.
  - `warm` — sampling phase. Periodic snapshots on the FW timeline at `interval`-tick granularity, stop after `count` snapshots.
  - `ff` — fast-forward variant (similar to warm; differences are localised in `src/mode/`).
- **`src/components/cache_hierarchy/parallel_hierarchy/mod.rs:183`** — separately, `mode=pure_fill` switches the cache hierarchy into an initial cold-fill warming run that loads the working set from a previous snapshot (controlled by `prefix` and `warm_ratio`). This is independent of the mode driver.

So *"mode"* overloads two semantics depending on which component reads it.

### Snapshot format

`snapshot_format` (see `src/mode/warm.rs`) maps to QEMU plugin snapshot formats:
- `zstd` → `QEMU_PLUGIN_SNAPSHOT_FORMAT_EXTERNAL_ZSTD`
- `incremental` → `QEMU_PLUGIN_SNAPSHOT_FORMAT_EXTERNAL_INCREMENTAL_DELTA`
- `incremental_first_base` (default) → `QEMU_PLUGIN_SNAPSHOT_FORMAT_EXTERNAL_INCREMENTAL_BASE`

### Plugin hooks observed

- `vcpu_tb_trans(plugin_id, tb)` — called per translation block; instruments memory and execution callbacks.
- `savevm_cb(name)` — called on QEMU savevm events; serialises warm state and checks if all cores are "warmed" so the run can terminate early.

### Checkpoint output

JSON (optionally zstd-compressed). One file per sampling unit. Carries:
- Cache hierarchy: per-core L1i/L1d, per-core or shared L2, sliced directory in MSI states.
- TLBs: per-core ITLB/DTLB (L1), shared STLB (L2).
- Branch predictor: per-core BTB.
- Per-core virtual-time (`vtime`) timestamp.

These are read by Flexus via the parent's `checkpoint_conversion` binary, which folds them into `flexus_configuration.json`.

## Conventions and gotchas

- **`parameter.rs` is regenerated per experiment.** Don't treat the checked-in `CORE_COUNT` etc. as authoritative — `templates/parameter.rs.j2` is the source.
- **Vtime per core** is used to align checkpoints with timing-phase measurement timestamps; don't assume wall-clock or instruction count.
- **Mode overloading** — `mode=` is read by both the mode driver and the cache hierarchy with different value sets. When in doubt, grep the value in both places.
- **No top-level README.** The closest thing is `src/mode/README.md` and `src/components/cache_hierarchy/README.md` (terse).

## See also

- [../CORE_CLOCKS.md](../CORE_CLOCKS.md) — how fw-qemu's barrier and the per-core `quantum_size` / `check_period` machinery actually drive the `pf_periodic_check_cb` this plugin registers. WormCache is policy ("snapshot now?"); §6 calls out explicitly that WormCache is *not* part of the quantum mechanism. **Read this when debugging snapshot-firing or per-core vtime in checkpoints.** Surfaced as the `core-clocks` skill.
- [../CLAUDE.md](../CLAUDE.md) — qflex root: four-phase pipeline, sampling vocabulary (population / sample / sampling unit), `ExperimentContext`.
- [../fw-qemu/CLAUDE.md](../fw-qemu/CLAUDE.md) — the fast QEMU that loads this plugin via `-plugin` during phases 2–3.
- [../flexus/CLAUDE.md](../flexus/CLAUDE.md) — the timing model that consumes the checkpoints this plugin emits.
- [../timing-qemu/CLAUDE.md](../timing-qemu/CLAUDE.md) — timing QEMU (the binary Flexus runs in; **does not** load this plugin).
- [../timing-qemu/middleware/CLAUDE.md](../timing-qemu/middleware/CLAUDE.md) — QEMU↔Flexus IPC shim used in the timing phase, after the FW checkpoints from this plugin are loaded.
