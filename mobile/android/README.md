# 墨连 (MoLian) Android 客户端工程（Phase 3 骨架）

## 构建 `libmolian_ffi.so`（Rust 核心动态库）

```bash
cargo install cargo-ndk
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo ndk -t arm64-v8a -t armeabi-v7a -o mobile/android/app/src/main/jniLibs build --release -p molian-ffi
```

## 目录说明

- `app/src/main/java/cn/moyefu/molian/MoLianVpnService.kt`：系统 `VpnService` 虚拟网卡封装与 `NativeBridge` 声明。
- `crates/molian-ffi/`：C-ABI 核心导出（`molian_version`、`molian_generate_public_key`、`molian_start_vpn`、`molian_stop_vpn`、`molian_is_running`、`molian_free_string`）。
