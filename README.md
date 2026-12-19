# 墨连 (MoLian)

P2P 优先的内网穿透与虚拟局域网系统（Rust 单二进制核心 + 嵌入式 Vue 3 + Tailwind 现代化 Web 面板）。

- **公共服务器**：`natrce.moyefu.cn`（`--mode public`，强制关闭流量中转，仅 P2P 直连可用）
- **自建服务端**：`--mode self_hosted`（内置 SQLite，支持管理员开关打洞失败辅助中转、开放注册、SMTP 邮箱验证码、设备审批、固定虚拟 IP、跨账号邀请）
- **安全加密**：全通道 `X25519` 密钥交换 + `ChaCha20-Poly1305` 端到端加密（零知识，中转服务器也无法解密）

## 目录结构

- `crates/molian-proto`：协议帧头、消息类型、信令消息定义
- `crates/molian-crypto`：X25519 + BLAKE3 + ChaCha20-Poly1305 + 防重放窗口
- `crates/molian-nat`：STUN 探测、NAT 类型识别、UDP 打洞并发与对称型 NAT 端口预测
- `crates/molian-tun`：跨平台虚拟网卡抽象（MTU 默认 1400）
- `crates/molian-server`：服务端（HTTP/WS + SQLite + SMTP + UDP STUN + 嵌入式管理面板）
- `crates/molian-client`：客户端（本地管理 API + 嵌入式客户端面板）
- `web/server-ui`：服务端独立 Web 面板（Vue 3 + Vite + Tailwind CSS v4）
- `web/client-ui`：客户端独立 Web 面板（Vue 3 + Vite + Tailwind CSS v4）
- `scripts/build-web.ps1`：一键构建双前端静态资源供 `rust-embed` 打包
- `scripts/build-cross.sh`：Linux `x86_64/aarch64/armv7/arm/mips/mipsel` musl 静态交叉编译脚本
- `scripts/openwrt/molian.init`：OpenWrt `procd` 开机自启脚本

## 快速开始

### 1. 构建双端 Web 面板

```powershell
.\scripts\build-web.ps1
```

### 2. 编译与测试 Rust Workspace

> 需要安装 Rustup (`https://rustup.rs`) 以及 Windows C/C++ 构建工具（Visual Studio Build Tools 或 MinGW）。

```powershell
cargo test
cargo build --release
```

### 3. 运行服务端

- 公共纯 P2P 模式（禁用中转）：
```bash
./molian-server --mode public --listen 0.0.0.0:28681 --udp-port 3478 --db molian-public.db
```

- 自建模式（支持后台开启辅助中转）：
```bash
./molian-server --mode self_hosted --listen 0.0.0.0:28681 --udp-port 3478 --db molian-self.db
```

首次启动会在控制台打印一次性 `Setup Token`，访问 `http://IP:28681` 完成管理员账号初始化。

### 4. 运行客户端

```bash
./molian-client --server https://natrce.moyefu.cn --ui-listen 127.0.0.1:28680
```

在浏览器打开 `http://127.0.0.1:28680` 即可管理节点状态、子网路由与端口映射。
