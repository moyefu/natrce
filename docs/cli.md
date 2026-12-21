# 墨连 (MoLian) CLI 命令与运维手册

`molian-client` 与 `molian-server` 均基于 `clap` 提供完整的 `--help` 中文帮助、环境变量配置与运维管理子命令。

---

## 一、客户端 `molian-client`

### 1. 全局参数与环境变量

| 参数 | 环境变量 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `--ui-listen` | `MOLIAN_UI_LISTEN` | `127.0.0.1:28680` | 客户端本地 Web 面板监听地址 |
| `--server` | `MOLIAN_SERVER` | `https://natrce.moyefu.cn` | 墨连信令服务端地址 |
| `--stun` | `MOLIAN_STUN` | `""`（自动发现） | STUN/UDP 打洞反射地址，如 `stun.moyefu.cn:23478` |
| `--config` | `MOLIAN_CONFIG` | 系统默认配置路径 | 自定义加密配置文件路径 |
| `--ui-password` | `MOLIAN_UI_PASSWORD` | 无 | 启动时直接写入独立控制台密码 |
| `--account` | `MOLIAN_ACCOUNT` | 无 | 启动时自动登录的账号（用户名或邮箱） |
| `--password` | `MOLIAN_PASSWORD` | 无 | 启动时自动登录的密码 |
| `--auto-host` | `MOLIAN_AUTO_HOST` | `false` | 启动后自动创建/开启房主房间并在终端打印房间号与状态 |
| `--room-name` | `MOLIAN_ROOM_NAME` | `我的墨连服务` | 自动开房的房间名称 |
| `--room-mode` | `MOLIAN_ROOM_MODE` | `port_forward` | 自动开房模式：`subnet`（虚拟子网）/ `port_forward`（端口映射） |
| `--room-pin` | `MOLIAN_ROOM_PIN` | 无 | 自动开房的可选密码（1–32 位字母/数字/特殊符号） |
| `--cidr` | `MOLIAN_CIDR` | `10.144.0.0/24` | 自动开房的虚拟子网 CIDR |

### 2. 子命令一览

| 命令 | 说明 |
| :--- | :--- |
| `install` | 安装为系统开机自启服务并启动（Linux `systemd` / Windows 计划任务 `MoLianClient`） |
| `uninstall` | 卸载系统开机自启服务 |
| `start` / `stop` / `restart` / `status` | 启动 / 停止 / 重启 / 查看系统服务状态 |
| `run` | 前台运行客户端（不加子命令时的默认行为） |
| `set-console-password <密码>` | 设置独立控制台访问密码（与账号密码分离） |
| `clear-console-password` | 清除控制台访问密码，恢复免密访问 |
| `show-console-password` | 查看当前已设置的控制台访问密码 |
| `logout` | 退出当前保存的墨连账号登录并关闭自动重连 |
| `info` | 查看本地配置摘要（绑定账号、房间、虚拟 IP、自动重连、是否设密等，已脱敏） |
| `reset-config` | 删除并重置本地 `MLENC1:` 加密配置文件 |
| `version` / `-V` / `--version` | 查看客户端版本号与运行平台信息 |
| `-h` / `--help` | 打印完整命令行帮助 |

> 提示：修改控制台密码或执行 `logout` 后，如果后台服务正在运行，请执行 `./molian-client restart` 使其立即生效。

---

## 二、服务端 `molian-server`

### 1. 全局参数与环境变量

| 参数 | 环境变量 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `--listen` | `MOLIAN_LISTEN` | `0.0.0.0:28681` | HTTP + WebSocket + Web 面板监听地址 |
| `--udp-port` | `MOLIAN_UDP_PORT` | `3478` | UDP STUN / 打洞探测端口（公共服推荐 `23478`） |
| `--stun-host` | `MOLIAN_STUN_HOST` | `""`（同源主机） | 对外公布的 STUN 域名或 IP（双域名填 `stun.moyefu.cn`） |
| `--db` | `MOLIAN_DB` | `molian-server.db` | SQLite 数据库文件路径 |
| `--mode` | `MOLIAN_MODE` | `self_hosted` | `public`（新房默认关中转）/ `self_hosted`（新房默认开中转） |
| `--jwt-secret` | `MOLIAN_JWT_SECRET` | 自动生成并持久化 | JWT 签名密钥 |

### 2. 子命令一览

| 命令 | 说明 |
| :--- | :--- |
| `install` | 安装为系统开机自启服务并启动（Linux `systemd` / Windows 计划任务 `MoLianServer`） |
| `uninstall` | 卸载系统开机自启服务（保留 SQLite 数据库） |
| `start` / `stop` / `restart` / `status` | 启动 / 停止 / 重启 / 查看系统服务状态 |
| `run` | 前台运行服务端（不加子命令时的默认行为） |
| `reset-admin <账号或邮箱> <新密码>` | 直接重置 SQLite 中对应账号的登录密码（Argon2id） |
| `info` | 查看数据库路径、运行模式、监听地址、STUN 配置及用户/房间数统计 |
| `version` / `-V` / `--version` | 查看服务端版本号与运行平台信息 |
| `-h` / `--help` | 打印完整命令行帮助 |

---

## 三、常见问题排查

1. **忘记控制台密码**：
   ```bash
   ./molian-client show-console-password
   # 或直接清除
   ./molian-client clear-console-password
   ./molian-client restart
   ```
2. **忘记服务端管理员密码**：
   ```bash
   ./molian-server reset-admin admin 新密码123 --db /opt/molian/molian.db
   ```
3. **跨机器复制 `molian-client.json` 提示无法解密**：
   这是预期安全机制。配置文件使用本机硬件/系统指纹派生 `ChaCha20-Poly1305` 密钥加密，复制到其他机器后会自动重置，需重新登录账号。
4. **Windows `install` 失败**：
   创建开机启动计划任务（`/SC ONSTART /RL HIGHEST`）需要以**管理员权限**打开 PowerShell / CMD 后再执行 `./molian-client.exe install`。
5. **虚拟子网切换报 `Device or resource busy`**：
   刚从 `subnet` 切回再切入时旧网卡句柄可能短暂未释放，重启一次客户端即可恢复。
