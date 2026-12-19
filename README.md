# 墨连 (MoLian)

**墨连（MoLian）** 是一款 P2P 优先的内网穿透与虚拟局域网系统，采用 **Rust 单二进制核心 + 内嵌 Vue 3 + Tailwind CSS v4 现代化 Web 面板**，体积小、零外部依赖、强兼容（Windows / Linux / ARM & MIPS 路由器 / macOS / 后续 Android）。

- **公共服务器与自建服务器本质相同**：都是同一套 `molian-server` 程序。
  - `--mode public`（如 `natrce.moyefu.cn`）：强制锁死关闭流量中转，**仅允许 P2P 打洞成功的直连节点使用**；
  - `--mode self_hosted`：自建模式，后台可自由开关「打洞失败辅助中转」，并支持限速、开放注册、SMTP 邮箱验证码、设备审批与固定虚拟 IP。
- **端到端加密（E2EE）**：全通道采用 `X25519` 密钥交换 + `BLAKE3` 密钥派生 + `ChaCha20-Poly1305` 加密与防重放窗口，中转服务器也无法解密业务数据。
- **双域名兼容 Cloudflare**：信令/Web 面板可走 Cloudflare HTTPS/WSS 代理（`natrce.moyefu.cn`），UDP 打洞探测独立走灰色云朵域名（`stun.moyefu.cn:3478`）。

## 文档导航

- 📘 **搭建与部署教程**：[docs/deploy.md](docs/deploy.md)（包含双域名 Cloudflare 反代、单域名反代、纯 IP 直连、服务管理命令 `install/start/stop/restart/status`）
- 🛠️ **编译与交叉编译教程**：[docs/build.md](docs/build.md)（包含 Web 面板构建、Docker Linux/Windows 交叉编译、ARM/MIPS 路由器构建）

## 仓库结构

```text
├── crates/
│   ├── molian-proto/     # 20B 极简二进制帧头、信令协议与模式定义
│   ├── molian-crypto/    # X25519 + BLAKE3 + ChaCha20-Poly1305 + 防重放窗口
│   ├── molian-nat/       # STUN 探测、NAT 分类、UDP/TCP 打洞与对称 NAT 预测
│   ├── molian-tun/       # 跨平台虚拟网卡抽象与无网卡端口映射代理
│   ├── molian-server/    # 服务端：HTTP/WS + SQLite + SMTP + STUN + 嵌入管理面板
│   └── molian-client/    # 客户端：本地 API + 信令客户端 + 嵌入客户端面板
├── web/
│   ├── server-ui/        # 服务端独立 Web 面板 (Vue 3 + Tailwind CSS v4)
│   └── client-ui/        # 客户端独立 Web 面板 (Vue 3 + Tailwind CSS v4)
├── scripts/
│   ├── build-web.ps1     # 双端前端一键构建脚本
│   ├── build-cross.sh    # Linux x86_64/arm64/armv7/arm/mips/mipsel 交叉编译脚本
│   └── openwrt/          # OpenWrt procd 启动脚本
└── docs/
    ├── deploy.md         # 服务端/客户端完整部署教程
    └── build.md          # 编译与交叉编译教程
```

## 快速上手

1. **服务端**：参考 [docs/deploy.md](docs/deploy.md) 部署并执行：
   ```bash
   ./molian-server install --mode public --listen 127.0.0.1:28681 --udp-port 3478 --stun-host stun.moyefu.cn
   ```
2. **客户端**：
   ```bash
   ./molian-client --server https://natrce.moyefu.cn --stun stun.moyefu.cn:3478 --ui-listen 127.0.0.1:28680
   ```
   浏览器打开 `http://127.0.0.1:28680` 即可使用。
