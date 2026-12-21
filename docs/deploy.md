# 墨连 (MoLian) 部署与运维教程

> 说明：**公共服务器**（`natrce.moyefu.cn`）与**自建服务器**使用**同一个二进制程序 `molian-server`**，唯一区别是启动参数：
> - `--mode public`：新房间默认关闭流量中转（公共服防蹭带宽，仅 P2P 直连可用；管理员可在「活跃房间监控」按房间单独开启白名单中转）；
> - `--mode self_hosted`：新房间默认开启「打洞失败辅助中转」，管理员可在「活跃房间监控」按房间独立开关并设置全局限速。

---

## 一、防火墙 / 云安全组放行端口

| 端口 | 协议 | 用途 | 是否必须 |
| :--- | :--- | :--- | :--- |
| `23478`（默认 `3478`） | **UDP** | STUN 公网地址探测与打洞反射（与 `--udp-port` 保持一致） | **必须** |
| `28681` | TCP | HTTP API / WebSocket 信令 / 服务端 Web 面板（反代后可只监听 `127.0.0.1`） | 必须 |
| `80` / `443` | TCP | 使用 Caddy / Nginx 配置域名 HTTPS 反代时开放 | 使用域名时必须 |

---

## 二、服务管理命令

`molian-server` 与 `molian-client` 均内置开机自启服务管理命令：
- **Linux**：自动生成并托管 `systemd` 单元（`/etc/systemd/system/molian-*.service`）
- **Windows**：自动注册计划任务 `schtasks`（`/SC ONSTART /RL HIGHEST /F`，无需 NSSM）

```bash
# 服务端安装为开机自启服务并立即启动
./molian-server install --mode public --listen 127.0.0.1:28681 --udp-port 23478 --stun-host stun.moyefu.cn --db /opt/molian/molian.db

# 常用控制命令（客户端与服务端一致）
./molian-server status     # 查看运行状态
./molian-server start      # 启动
./molian-server stop       # 停止
./molian-server restart    # 重启
./molian-server uninstall  # 卸载服务（不删除数据库/配置）

# 查看启动日志与一次性初始化 Setup Token
journalctl -u molian-server -n 30 --no-pager
```

更多 CLI 命令（重置管理员密码、控制台密码管理、退出登录等）见 [docs/cli.md](cli.md)。

---

## 三、四种服务端部署方式

### 方式 1：双域名部署（推荐，兼容 Cloudflare 代理）

因为 Cloudflare 免费/普通代理（橙色云朵）不支持任意 UDP 端口转发，使用双域名可以**既隐藏 Web 面板源站 IP，又保证 UDP STUN 打洞直连**：

| 域名 | Cloudflare 代理状态 | 指向 | 用途 |
| :--- | :--- | :--- | :--- |
| `natrce.moyefu.cn` | **🟠 已代理（橙色云朵）** | 服务器 IP | Web 面板 + HTTP API + `wss://natrce.moyefu.cn/ws/signaling` |
| `stun.moyefu.cn` | **⚪ 仅 DNS（灰色云朵）** | 服务器 IP | UDP `23478` STUN 探测与打洞反射 |

1. 上传 `molian-server` 到 `/opt/molian/` 并授权：
   ```bash
   mkdir -p /opt/molian
   chmod +x /opt/molian/molian-server
   ```
2. 安装并启动服务端：
   ```bash
   /opt/molian/molian-server install \
     --mode public \
     --listen 127.0.0.1:28681 \
     --udp-port 23478 \
     --stun-host stun.moyefu.cn \
     --db /opt/molian/molian-public.db
   ```
3. 配置 Caddy 反向代理（`/etc/caddy/Caddyfile`）：
   ```caddyfile
   natrce.moyefu.cn {
       reverse_proxy 127.0.0.1:28681
   }
   ```
   或 Nginx 反向代理（需支持 WebSocket 升级）：
   ```nginx
   server {
       listen 443 ssl http2;
       server_name natrce.moyefu.cn;

       location /ws/signaling {
           proxy_pass http://127.0.0.1:28681;
           proxy_http_version 1.1;
           proxy_set_header Upgrade $http_upgrade;
           proxy_set_header Connection "upgrade";
           proxy_set_header Host $host;
           proxy_set_header X-Real-IP $remote_addr;
       }

       location / {
           proxy_pass http://127.0.0.1:28681;
           proxy_set_header Host $host;
           proxy_set_header X-Real-IP $remote_addr;
           proxy_set_header X-Forwarded-Proto $scheme;
       }
   }
   ```
4. Cloudflare SSL/TLS 模式设为 **Full**（完全）或 **Full (strict)**，并确保开启 WebSockets 开关。

---

### 方式 2：单域名直连（灰色云朵，最简单）

将域名在 Cloudflare 设为 **仅 DNS（灰色云朵）**，不填 `--stun-host`（客户端自动使用信令域名同源主机 + `--udp-port` 做 STUN 探测）：

```bash
/opt/molian/molian-server install \
  --mode self_hosted \
  --listen 127.0.0.1:28681 \
  --udp-port 23478 \
  --db /opt/molian/molian-self.db
```

---

### 方式 3：无域名纯 IP 部署（内网 / 临时测试 / 自建极简版）

直接监听 `0.0.0.0:28681`（**不需要 Caddy/Nginx**）：

```bash
/opt/molian/molian-server install \
  --mode self_hosted \
  --listen 0.0.0.0:28681 \
  --udp-port 23478 \
  --db /opt/molian/molian-self.db
```

浏览器直接访问 `http://<你的服务器IP>:28681`。
客户端连接时填 `--server http://<你的服务器IP>:28681 --stun <你的服务器IP>:23478`。

---

### 方式 4：Docker / Docker Compose 部署

仓库内置 [Dockerfile.server](../Dockerfile.server)、[Dockerfile.client](../Dockerfile.client) 与 [docker-compose.yml](../docker-compose.yml)，推送 `v*` tag 后会自动发布镜像至 GHCR：

- 服务端：`ghcr.io/moyefu/natrce-server:latest`
- 客户端：`ghcr.io/moyefu/natrce-client:latest`

```bash
docker compose up -d
```

---

## 四、首次初始化管理员

1. 访问服务端根路径 `/` 显示墨连官网简介页，点击右上角 **「登录 / 进入控制台」**。
2. 查看服务端日志中的一次性 `Setup Token`：
   ```bash
   journalctl -u molian-server -n 30 --no-pager
   ```
3. 填入 `Setup Token`、管理员邮箱、用户名和密码（至少 8 位）完成初始化。
4. 进入管理员控制台后可管理：
   - **概览仪表盘**：在线节点、房间数、运行模式与系统状态。
   - **活跃房间监控**：按房间独立开关 **「打洞失败辅助中转」**、**「允许申报多子网」** 或强制关闭违规房间。
   - **设备与审批 / 用户管理 / 审计日志**。
   - **系统与 SMTP**：配置开放注册、注册邮箱验证码、默认多子网权限与中转限速。

---

## 五、客户端运行与安全提示

### Linux / Windows 桌面
```bash
# 连接公共双域名服务器
./molian-client --server https://natrce.moyefu.cn --stun stun.moyefu.cn:23478 --ui-listen 127.0.0.1:28680

# 以管理员权限安装开机自启（Windows 自动注册计划任务 MoLianClient）
./molian-client install --server https://natrce.moyefu.cn --stun stun.moyefu.cn:23478 --ui-listen 127.0.0.1:28680
```
打开 `http://127.0.0.1:28680` 登录账号进入「组网大厅」。
- 若创建/加入的是 **虚拟子网模式（`subnet`）**，Windows 需要管理员权限、Linux 需要 `root` 或 `CAP_NET_ADMIN` 来创建 `tun-rs` 虚拟网卡。
- 若使用 **端口映射模式（`port_forward`）**，无需虚拟网卡权限，房主与房客均可添加本地 TCP 端口映射规则。
- 若将 `--ui-listen` 监听到 `0.0.0.0:28680` 给局域网管理，**请务必设置独立控制台密码**（Web 面板或 CLI `set-console-password`）。

### OpenWrt 路由器
参考 [scripts/openwrt/molian.init](../scripts/openwrt/molian.init) 放入 `/etc/init.d/molian` 并执行：
```bash
chmod +x /etc/init.d/molian
/etc/init.d/molian enable
/etc/init.d/molian start
```
