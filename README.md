# 墨连 (MoLian)

**墨连（MoLian）** 是一款 P2P 优先的内网穿透与虚拟局域网系统，采用 **Rust 单二进制核心 + 内嵌 Vue 3 + Tailwind CSS v4 现代化 Web 面板**，体积小、零外部依赖、强兼容（Windows / Linux / ARM & MIPS 路由器 / macOS / Android）。

> 一键内网穿透能够实现两点之间的 P2P 直连内网穿透，在连接双方都没有公网 IP 和 IPv6 的情况下，可满足包括对称型 NAT 在内的大多数连接需求。数据传输采用端到端加密，无第三方明文经手，节约成本并提高传输速度与私密性。

---

## 核心特性

- **公共服与自建服同源**：都是同一个 `molian-server` 二进制，区别仅在 `--mode` 参数：
  - `--mode public`（如 `natrce.moyefu.cn`）：新房间**默认关闭中转**（仅 P2P 直连可用）；管理员可在「活跃房间监控」中按房间单独开启白名单中转。
  - `--mode self_hosted`：自建模式，新房间**默认开启**「打洞失败辅助中转」，管理员同样可在「活跃房间监控」按房间独立开关。
- **双域名兼容 Cloudflare**：信令/Web 面板走橙色云朵 HTTPS/WSS 代理（`natrce.moyefu.cn`），UDP STUN 打洞探测独立走灰色云朵域名（`stun.moyefu.cn:23478`）。
- **端到端零知识加密（E2EE）**：全通道采用 `X25519` 密钥交换 + `BLAKE3` 密钥派生 + `ChaCha20-Poly1305` 加密与防重放窗口，中转服务器也无法解密业务数据。
- **一人一房 + 8 位房间号 + 二选一模式**：
  - 每个账号绑定唯一 8 位纯数字房间号（仅房主在线的房间在列表中可见），可选 **1–32 位**房间密码（支持字母、数字及常见特殊符号）。
  - **虚拟子网模式（`subnet`）**：按需创建真实 `tun-rs` 虚拟网卡，房主固定分配 `.1`，成员自动分配 `.2` 起；支持由服务端按房间授权的多子网路由申报（`allow_multi_subnet`）。
  - **端口映射模式（`port_forward`）**：免虚拟网卡，房主与加入方均可配置本地 TCP 端口转发并实时回显监听/错误状态。
- **NAT 分档中文评级**：自动探测并按 `完美 / 优秀 / 良好 / 一般 / 较差 / 极差` 六档展示，内置对称型 NAT 步长与生日攻击预测算法。
- **无人值守模式**：房主启动后自动开房；房客启动后立即首次尝试连接并定期重试（手动离开房间自动关闭无人值守）。
- **机器绑定加密配置 & 独立控制台密码**：
  - 客户端本地配置 `molian-client.json` 使用 `MLENC1:` + `ChaCha20-Poly1305` 加密，密钥绑定本机机器指纹，复制到他人电脑无法解密。
  - 独立于账号密码的 **UI 控制台密码**：未设置时可直接访问并在顶部与终端输出风险警告；设置后访问面板须解锁。
- **完整 CLI 与自启服务**：内置 `install` / `uninstall` / `start` / `stop` / `restart` / `status`（Linux `systemd` / Windows `schtasks` 计划任务），以及密码管理、登出、配置重置、服务端管理员密码重置等命令。
- **全平台发布**：GitHub Actions 在推送 `v*` 标签时自动构建 Linux 多架构静态二进制（`x86_64` / `aarch64` / `armv7` / `mips` / `mipsel`）、Windows、macOS（Intel & Apple Silicon）、Android APK 与 GHCR Docker 镜像。

---

## 文档导航

- 📘 **搭建与部署教程**：[docs/deploy.md](docs/deploy.md)（双域名 CF 反代、单域名、纯 IP、Docker Compose、OpenWrt、首次初始化）
- ⌨️ **CLI 命令与运维手册**：[docs/cli.md](docs/cli.md)（客户端/服务端全部子命令、环境变量、自启服务说明与常见问题）
- 🛠️ **编译与交叉编译教程**：[docs/build.md](docs/build.md)（前端构建、Docker 一键编译、Windows/ARM/MIPS 交叉编译、GitHub Actions CI）

---

## 仓库结构

```text
├── crates/
│   ├── molian-proto/     # 20B 极简二进制帧头、信令协议与模式定义
│   ├── molian-crypto/    # X25519 + BLAKE3 + ChaCha20-Poly1305 + 防重放窗口
│   ├── molian-nat/       # STUN 探测、NAT 分类、UDP/TCP 打洞与对称 NAT 预测
│   ├── molian-tun/       # 跨平台 tun-rs 虚拟网卡与无网卡 TCP 端口映射代理
│   ├── molian-ffi/       # C-ABI 与 Android JNI 桥接库
│   ├── molian-server/    # 服务端：HTTP/WS + SQLite + SMTP + STUN + 嵌入管理面板
│   └── molian-client/    # 客户端：本地 API + 信令/数据面 + 无人值守 + 嵌入面板
├── web/
│   ├── server-ui/        # 服务端官网首页 + 运维控制台 (Vue 3 + Tailwind CSS v4)
│   └── client-ui/        # 客户端现代化面板 (Vue 3 + Tailwind CSS v4)
├── mobile/android/       # Android 客户端工程 (Kotlin + VpnService + WebView)
├── scripts/
│   ├── build-web.ps1     # 双端前端一键构建脚本
│   ├── build-cross.sh    # Linux 多架构路由器交叉编译脚本
│   └── openwrt/          # OpenWrt procd 启动脚本
├── Dockerfile.server     # 服务端容器镜像构建文件
├── Dockerfile.client     # 客户端容器镜像构建文件
├── docker-compose.yml    # 一键容器编排示例
└── docs/
    ├── deploy.md         # 部署与运维教程
    ├── cli.md            # CLI 子命令与排障手册
    └── build.md          # 编译与交叉编译教程
```

---

## 快速上手

1. **服务端**：参考 [docs/deploy.md](docs/deploy.md) 部署并执行：
   ```bash
   ./molian-server install --mode public --listen 127.0.0.1:28681 --udp-port 23478 --stun-host stun.moyefu.cn
   ```
2. **客户端**：
   ```bash
   ./molian-client --server https://natrce.moyefu.cn --stun stun.moyefu.cn:23478 --ui-listen 127.0.0.1:28680
   ```
   浏览器打开 `http://127.0.0.1:28680` 登录账号，在 **组网大厅** 中一键开房或输入 8 位房间号加入即可。
