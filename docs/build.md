# 墨连 (MoLian) 编译与交叉编译教程

墨连使用 **Rust Workspace + 内嵌 Vue 3 静态前端**（`rust-embed`）。**务必先构建前端 `dist/`，再执行 `cargo build`**，这样生成的二进制才是完整单文件。

---

## 一、构建双端 Web 面板（前置步骤）

需要 Node.js 18+：

### Windows (PowerShell)
```powershell
cd web\server-ui && npm install && cd ..\..
cd web\client-ui && npm install && cd ..\..
.\scripts\build-web.ps1
```

### Linux / macOS
```bash
(cd web/server-ui && npm install && npm run build)
(cd web/client-ui && npm install && npm run build)
```

---

## 二、本机原生编译与测试

需要安装 Rustup（`https://rustup.rs`）；Windows 下需额外安装 Visual Studio Build Tools（C++ 桌面开发组件）或 MinGW-w64。

```bash
# 运行单元测试
cargo test --workspace

# 编译最小体积 Release 二进制
cargo build --release -p molian-server -p molian-client
```

产物位于 `target/release/`。

---

## 三、使用 Docker 一键编译（推荐，免装本机 Rust）

### 1. 编译 Linux x86_64
```bash
docker run --rm \
  -v "$(pwd):/workspace" \
  -v "molian-cargo-cache:/usr/local/cargo/registry" \
  -v "molian-target-cache:/workspace/target" \
  -w /workspace rust:bookworm \
  bash -c "cargo build --release -p molian-server -p molian-client && mkdir -p dist/bin && cp target/release/molian-server target/release/molian-client dist/bin/"
```

### 2. 交叉编译 Windows x86_64 `.exe`
```bash
docker run --rm \
  -v "$(pwd):/workspace" \
  -v "molian-cargo-cache:/usr/local/cargo/registry" \
  -v "molian-target-cache:/workspace/target" \
  -w /workspace rust:bookworm \
  bash -c "apt-get update && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 && rustup target add x86_64-pc-windows-gnu && export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar && cargo build --release --target x86_64-pc-windows-gnu -p molian-server -p molian-client && mkdir -p dist/bin && cp target/x86_64-pc-windows-gnu/release/*.exe dist/bin/"
```

### 3. 交叉编译 Linux ARM64 / ARMv7
```bash
docker run --rm \
  -v "$(pwd):/workspace" \
  -v "molian-cargo-cache:/usr/local/cargo/registry" \
  -v "molian-target-cache:/workspace/target" \
  -w /workspace rust:bookworm \
  bash -c "apt-get update && apt-get install -y --no-install-recommends gcc-aarch64-linux-gnu gcc-arm-linux-gnueabihf && rustup target add aarch64-unknown-linux-gnu armv7-unknown-linux-gnueabihf && export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER=arm-linux-gnueabihf-gcc CC_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-gcc AR_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-ar && cargo build --release --target aarch64-unknown-linux-gnu -p molian-server -p molian-client && cargo build --release --target armv7-unknown-linux-gnueabihf -p molian-client"
```

---

## 四、Linux 多架构 / 路由器静态编译（musl）

仓库提供了 [scripts/build-cross.sh](../scripts/build-cross.sh)，基于 `cross` 编译 `musl` 全静态二进制，并自动尝试使用 `upx` 进一步压缩体积：

```bash
cargo install cross
chmod +x scripts/build-cross.sh
./scripts/build-cross.sh
```

---

## 五、Android 与多平台构建说明

仓库已内置 [mobile/android](../mobile/android) 工程及 [.github/workflows/release.yml](../.github/workflows/release.yml) 自动化构建配置，支持产物包括：

- Linux `musl` 全静态：`x86_64`、`aarch64`、`armv7`、`mips`、`mipsel`
- Windows：`x86_64-pc-windows-msvc`（`.exe`）
- macOS：`aarch64-apple-darwin`（Apple Silicon）、`x86_64-apple-darwin`（Intel）
- Android：`molian-ffi` JNI（`arm64-v8a` / `armeabi-v7a`）+ `molian-android-debug.apk`
- Docker 镜像：`ghcr.io/moyefu/natrce-server:<tag>` 与 `ghcr.io/moyefu/natrce-client:<tag>`
