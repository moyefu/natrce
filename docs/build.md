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

---

## 四、Linux 多架构 / 路由器交叉编译（ARM / ARM64 / MIPS / MIPSEL）

仓库提供了 [scripts/build-cross.sh](file:///e:/natrce/scripts/build-cross.sh)，基于 `cross` 工具编译 `musl` 全静态二进制，并自动尝试使用 `upx` 进一步压缩体积：

```bash
cargo install cross
chmod +x scripts/build-cross.sh
./scripts/build-cross.sh
```

支持的默认目标：
- `x86_64-unknown-linux-musl`
- `aarch64-unknown-linux-musl`（ARM64 软路由 / 树莓派 / NAS）
- `armv7-unknown-linux-musleabihf`（ARMv7 硬路由）
- `arm-unknown-linux-musleabi`（老款 ARM 路由器）
- `mips-unknown-linux-musl` / `mipsel-unknown-linux-musl`（MIPS 路由器）

---

## 五、当前实测体积参考（未加 UPX）

| 平台 | 客户端 (`molian-client`) | 服务端 (`molian-server`) |
| :--- | :--- | :--- |
| Linux x86_64 | ~1.9 MB | ~4.9 MB |
| Windows x86_64 | ~1.6 MB | ~4.3 MB |
