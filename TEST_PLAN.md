# 墨连 (MoLian) 回归与联调测试规范（TEST_PLAN.md）

> **用途**：每次发版或改动核心功能后，均按本清单逐项验证，确保基础服务、认证、房间生命周期、P2P/转发、设备管控、自动重连与 CLI 全部到位。  
> **安全约定**：本文件严禁写入任何 SSH 密码、管理员密码或明文私钥。

---

## 一、基础健康与服务生命周期

- [ ] **T1.1** `cargo test --workspace` 全部通过（无回归失败）
- [ ] **T1.2** 前端构建通过（`web/server-ui` 与 `web/client-ui` `npm run build`）
- [ ] **T1.3** `molian-server status` / `molian-client status` 均为 `active (running)`
- [ ] **T1.4** `GET /api/health` 返回 `{"status":"ok","service":"molian-server"}`
- [ ] **T1.5** `GET /api/public/info` 返回正确的 `server_mode`、`stun_host`、`stun_port`、`relay_allowed`
- [ ] **T1.6** `molian-server info` 与 `molian-client info` 正常输出摘要信息

## 二、CLI 命令与控制台密码安全

- [ ] **T2.1** `molian-server --help` 与 `molian-client --help` 中文参数与子命令完整（含 `--account` / `--password` / `--auto-host` / `--room-mode` / `--room-pin`）
- [ ] **T2.2** 独立控制台密码链路：`set-console-password` → `show-console-password` → Web 面板返回 `401` 拦截 → `clear-console-password` → 恢复免密访问（并显示风险警告）
- [ ] **T2.3** 客户端本地配置 `molian-client.json` 为 `MLENC1:` 密文格式，不泄露明文密码与私钥

## 三、账号体系、房间生命周期与一致性校验

- [ ] **T3.1** 账号登录 `POST /api/auth/login` 正常签发 JWT
- [ ] **T3.2** 一人一房：创建房间返回固定 **8 位纯数字房间号**、`room_version`、`room_mode`
- [ ] **T3.3** 房间密码支持 **1–32 位**字母/数字/常见特殊符号（不含空格），重复开房仅回写 `host_device_id` 时不误清空密码
- [ ] **T3.4** 房号在线与一致性检测：`GET /api/rooms/status?room_code=...&room_mode=...&pin=...` 正确返回 `host_online`、`last_reason`（`online`/`offline`/`closed`/`config_changed`）、`room_version`、`mode_match`、`pin_match`、`consistent`
- [ ] **T3.5** 房主主动关闭房间（`POST /api/rooms/close`）：立即更新 `last_reason = 'closed'` 并踢出在线房客；房主意外断线给予 **30 秒宽限期**
- [ ] **T3.6** 房主变更 `room_mode` 或密码：`room_version` 递增并踢出在线房客；房客 `Hello` 校验版本不一致被拒；房客自动重连检测到不一致后自动停止并记录原因

## 四、设备聚合、机器码、封禁与防多开

- [ ] **T4.1** 客户端注册设备时上报稳定 16 位 `machine_id` 与 `ui_port`
- [ ] **T4.2** `GET /api/devices` 返回 `machine_id`、`ui_port`、`last_public_ip`、`machine_banned`、`ip_banned`、`block_multi_connect`
- [ ] **T4.3** 服务端管理接口可用且可恢复：
  - `GET /api/admin/bans`
  - `PATCH /api/admin/machines/{machine_id}/policy`（开启禁多开 / 关闭禁多开）
  - `POST /api/admin/bans/machine`（封禁测试机器码 → 验证出现在黑名单 → 解封恢复）
  - `POST /api/admin/bans/ip`（封禁测试 IP → 验证出现在黑名单 → 解封恢复）
- [ ] **T4.4** 服务端「设备与审批」面板按 `machine_id` 聚合可展开明细，支持按机器码 / 机器名 / 虚拟 IP / 公网 IP / 端口 / 状态搜索筛选

## 五、组网数据面与端口映射

- [ ] **T5.1** 虚拟子网模式（`subnet`）：房主默认 `.1`，成员从 `.2` 起，跨公网 P2P 直连 `ping` 与 TCP 访问正常
- [ ] **T5.2** 端口映射模式（`port_forward`）：免网卡，默认 `0.0.0.0` 监听，支持经 `X25519 + ChaCha20-Poly1305` E2EE 隧道转发至远端节点目标端口
- [ ] **T5.3** 活跃房间监控按房间独立开关「辅助中转」与「多子网申报」生效

## 六、自动重连（原无人值守）与重启恢复

- [ ] **T6.1** `systemctl restart molian-client` 后房主自动恢复开房，状态与房间号不变
- [ ] **T6.2** 客户端手动点击离开房间后自动关闭「自动重连」，不会擅自重连
- [ ] **T6.3** 命令行 `--account` + `--password` + `--auto-host` + `--room-mode` 可直接完成登录并打印房间号与状态

## 七、多平台构建与文档检查

- [ ] **T7.1** 文档不包含内部 CI/tag 发布措辞（`README.md`、`docs/deploy.md`、`docs/cli.md`、`docs/build.md`）
- [ ] **T7.2** `DEV_ALIGN.md` 已同步最新需求与改动记录
- [ ] **T7.3** 本地常用测试版 `dist/bin/molian-server` 与 `dist/bin/molian-client`（Linux x86_64）已更新；全平台发布由标签 CI 产出
