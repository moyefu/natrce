<script setup>
import { ref, onMounted, onUnmounted } from 'vue'
import {
  Power,
  Globe,
  Network,
  SlidersHorizontal,
  Terminal,
  Plus,
  Trash2,
  Pencil,
  X,
  Shield,
  RefreshCw,
  LogOut,
  ChevronDown,
  ExternalLink,
  Copy,
  KeyRound,
  Server,
  LogIn,
  ArrowLeft,
  AlertTriangle,
} from 'lucide-vue-next'

const authed = ref(false)
const hasConsolePassword = ref(false)
const consolePwInput = ref('')
const uiMeta = ref({ has_saved_account: false, account_logged_in: false, has_console_password: false, server_url: 'https://natrce.moyefu.cn', os: '', arch: '' })
const tab = ref('overview')
const toast = ref('')
const loading = ref(false)
const showServerOpt = ref(false)

const loginForm = ref({
  account: '',
  password: '',
  server_url: 'https://natrce.moyefu.cn',
  stun_addr: '',
})
const createForm = ref({
  name: '我的墨连服务',
  cidr: '10.144.0.0/24',
  room_mode: 'port_forward', // port_forward | subnet
  room_pin: '',
})
const joinForm = ref({
  room_code: '',
  room_pin: '',
})

const status = ref({
  os: '',
  arch: '',
  role: 'none',
  logged_in: false,
  has_console_password: false,
  room_code: '',
  room_mode: 'port_forward',
  room_has_pin: false,
  allow_multi_subnet: false,
  unattended_enabled: false,
  unattended_role: '',
  unattended_room_code: '',
  user: null,
  connected: false,
  status_text: '未接入房间',
  server_mode: '',
  virtual_ip: '',
  tun_active: false,
  tun_error: null,
  forward_statuses: [],
  nat_type: 'unknown',
  relay_available: false,
  public_key: '',
  config: {
    server_url: 'https://natrce.moyefu.cn',
    stun_addr: '',
    device_name: '',
    preference: 'auto',
    mtu: 1400,
    network_id: '',
    device_id: '',
    token: '',
    subnet_routes: [],
    port_forwards: [],
  },
  networks: [],
  peers: [],
})

const logs = ref([])
const fwdModal = ref({
  open: false,
  editIndex: -1,
  saving: false,
  form: { name: '', protocol: 'tcp', bind_addr: '0.0.0.0', local_port: 8080, remote_vip: '10.144.0.1', remote_port: 80, enabled: true },
})
const routeModal = ref({
  open: false,
  editIndex: -1,
  saving: false,
  cidr: '',
})
let timer = null

function notify(msg) {
  toast.value = msg
  setTimeout(() => {
    if (toast.value === msg) toast.value = ''
  }, 3500)
}

function natInfo(nat) {
  const map = {
    open: { label: '公网直连', grade: '完美', cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' },
    full_cone: { label: '全锥形', grade: '优秀', cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' },
    restricted_cone: { label: '受限锥形', grade: '良好', cls: 'bg-sky-50 text-sky-700 dark:bg-sky-950 dark:text-sky-300' },
    port_restricted_cone: { label: '端口受限锥形', grade: '一般', cls: 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' },
    symmetric: { label: '对称型', grade: '较差', cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950 dark:text-amber-300' },
    blocked: { label: 'UDP 受阻', grade: '极差', cls: 'bg-rose-50 text-rose-700 dark:bg-rose-950 dark:text-rose-300' },
    unknown: { label: '未探测', grade: '未知', cls: 'bg-slate-100 text-slate-500 dark:bg-slate-800 dark:text-slate-400' },
  }
  return map[nat] || map.unknown
}

function forwardStatusFor(rule) {
  return (status.value.forward_statuses || []).find((f) => f.local_port === rule.local_port && f.name === rule.name)
}

async function api(path, opts = {}) {
  const res = await fetch(path, {
    credentials: 'same-origin',
    headers: { 'Content-Type': 'application/json' },
    ...opts,
  })
  const data = await res.json().catch(() => ({}))
  if (res.status === 401 && path !== '/api/auth/login') {
    authed.value = false
    throw new Error(data.error || '请先登录解锁控制台')
  }
  if (!res.ok) throw new Error(data.error || `请求失败 (${res.status})`)
  return data
}

async function bootstrap() {
  try {
    const meta = await fetch('/api/ui/state', { credentials: 'same-origin' }).then((r) => r.json())
    uiMeta.value = meta
    loginForm.value.server_url = meta.server_url || 'https://natrce.moyefu.cn'
    hasConsolePassword.value = !!meta.has_console_password
    authed.value = !!meta.authenticated
    if (authed.value) await refresh()
  } catch {
    // ignore
  }
}

async function doUnlockConsole() {
  if (!consolePwInput.value) return notify('请输入控制台密码')
  loading.value = true
  try {
    await api('/api/ui/unlock', { method: 'POST', body: JSON.stringify({ password: consolePwInput.value }) })
    consolePwInput.value = ''
    authed.value = true
    notify('控制台已解锁')
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function configureConsolePassword() {
  const pw = window.prompt('设置独立控制台密码（留空表示清除密码并允许免密访问）', '')
  if (pw === null) return
  try {
    const res = await api('/api/ui/password', {
      method: 'PUT',
      body: JSON.stringify({ console_password: pw.trim() }),
    })
    hasConsolePassword.value = !!res.has_console_password
    status.value.has_console_password = !!res.has_console_password
    notify(res.has_console_password ? '控制台密码已设置' : '已清除控制台密码（当前可免密访问）')
    await refresh()
  } catch (e) {
    notify(e.message)
  }
}

async function refresh() {
  if (!authed.value) return
  try {
    const [st, l] = await Promise.all([api('/api/status'), api('/api/logs')])
    status.value = st
    hasConsolePassword.value = !!st.has_console_password
    logs.value = l.logs || []
  } catch {
    // handled
  }
}

async function doLogin() {
  if (!loginForm.value.account.trim() || !loginForm.value.password) {
    return notify('请输入账号和密码')
  }
  loading.value = true
  try {
    await api('/api/auth/login', { method: 'POST', body: JSON.stringify(loginForm.value) })
    loginForm.value.password = ''
    authed.value = true
    notify('登录成功，请选择开启服务或加入在线房间')
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function doLogout() {
  try {
    await api('/api/auth/logout', { method: 'POST' })
    authed.value = false
    status.value.role = 'none'
    notify('已退出登录')
  } catch (e) {
    notify(e.message)
  }
}

async function doCreateRoom() {
  if (!createForm.value.name.trim()) return notify('请输入房间/服务名称')
  if (createForm.value.room_pin && (createForm.value.room_pin.trim().length > 32 || /\s/.test(createForm.value.room_pin.trim()))) {
    return notify('房间密码需为 1–32 位字母/数字/特殊符号（不含空格）')
  }
  loading.value = true
  try {
    const res = await api('/api/rooms/create', { method: 'POST', body: JSON.stringify(createForm.value) })
    notify(`服务已开启！8 位房间号：${res.room_code}`)
    tab.value = 'overview'
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function doJoinByCode() {
  if (!/^\d{8}$/.test(joinForm.value.room_code.trim())) {
    return notify('请输入 8 位纯数字房间号')
  }
  loading.value = true
  try {
    const res = await api('/api/rooms/join', { method: 'POST', body: JSON.stringify(joinForm.value) })
    notify(`已加入房间 ${res.room_code}（虚拟 IP: ${res.virtual_ip}）`)
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function doJoinExisting(netId) {
  loading.value = true
  try {
    const res = await api('/api/rooms/join', { method: 'POST', body: JSON.stringify({ network_id: netId }) })
    notify(`已接入在线房间 ${res.room_code}（虚拟 IP: ${res.virtual_ip}）`)
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function doLeaveRoom() {
  try {
    await api('/api/rooms/leave', { method: 'POST' })
    notify('已断开并返回大厅')
    await refresh()
  } catch (e) {
    notify(e.message)
  }
}

async function changePin() {
  const val = window.prompt('请输入新的房间密码（1–32 位字母/数字/特殊符号，留空取消密码）', '')
  if (val === null) return
  if (val.trim() !== '' && (val.trim().length > 32 || /\s/.test(val.trim()))) {
    return notify('房间密码需为 1–32 位字母/数字/特殊符号（不含空格）')
  }
  try {
    const res = await api('/api/rooms/pin', { method: 'PATCH', body: JSON.stringify({ room_pin: val.trim() }) })
    notify(res.has_pin ? '房间密码已更新' : '已取消房间密码')
    await refresh()
  } catch (e) {
    notify(e.message)
  }
}

async function copyRoomCode() {
  try {
    await navigator.clipboard.writeText(status.value.room_code)
    notify(`已复制房间号：${status.value.room_code}`)
  } catch {
    notify(`房间号：${status.value.room_code}`)
  }
}

async function toggleUnattended() {
  const next = !status.value.unattended_enabled
  try {
    await api('/api/unattended', {
      method: 'POST',
      body: JSON.stringify({ enabled: next }),
    })
    status.value.unattended_enabled = next
    notify(
      next
        ? (status.value.role === 'host'
            ? '已开启自动重连：下次启动将自动开房'
            : '已开启自动重连：启动立即自动重连（主动离开房间将自动关闭）')
        : '已关闭自动重连模式',
    )
    await refresh()
  } catch (e) {
    notify(e.message)
  }
}

async function persistConfig(nextConfig, successMsg = '配置已生效并加密保存') {
  const res = await api('/api/config', { method: 'PUT', body: JSON.stringify(nextConfig) })
  await refresh()
  const failed = (res.forward_statuses || []).find((f) => !f.active && f.error)
  if (res.tun_error) {
    notify(`已保存，但虚拟网卡创建失败：${res.tun_error}`)
  } else if (failed) {
    notify(`已保存，但「${failed.name}」监听失败：${failed.error}`)
  } else {
    notify(successMsg)
  }
  return res
}

async function saveConfig() {
  try {
    await persistConfig(status.value.config)
  } catch (e) {
    notify(e.message)
  }
}

function defaultPeerVip() {
  return status.value.peers?.[0]?.virtual_ip || '10.144.0.1'
}

function openAddForward() {
  fwdModal.value = {
    open: true,
    editIndex: -1,
    saving: false,
    form: {
      name: '',
      protocol: 'tcp',
      bind_addr: '0.0.0.0',
      local_port: 18080,
      remote_vip: defaultPeerVip(),
      remote_port: 80,
      enabled: true,
    },
  }
}

function openEditForward(idx) {
  const rule = status.value.config.port_forwards[idx]
  if (!rule) return
  fwdModal.value = {
    open: true,
    editIndex: idx,
    saving: false,
    form: {
      name: rule.name || '',
      protocol: rule.protocol || 'tcp',
      bind_addr: rule.bind_addr || '0.0.0.0',
      local_port: Number(rule.local_port) || 8080,
      remote_vip: rule.remote_vip || defaultPeerVip(),
      remote_port: Number(rule.remote_port) || 80,
      enabled: rule.enabled !== false,
    },
  }
}

function closeForwardModal() {
  fwdModal.value.open = false
}

async function submitForwardModal() {
  const f = fwdModal.value.form
  const name = (f.name || '').trim()
  const remoteVip = (f.remote_vip || '').trim()
  const localPort = Number(f.local_port)
  const remotePort = Number(f.remote_port)
  const idx = fwdModal.value.editIndex
  if (!name) return notify('请填写规则名称')
  if (!Number.isInteger(localPort) || localPort < 1 || localPort > 65535) return notify('本地端口需在 1–65535 之间')
  if (!remoteVip) return notify('请填写对端虚拟 IP')
  if (!Number.isInteger(remotePort) || remotePort < 1 || remotePort > 65535) return notify('远端端口需在 1–65535 之间')
  const list = [...(status.value.config.port_forwards || [])]
  if (f.enabled && list.some((r, i) => i !== idx && r.enabled && Number(r.local_port) === localPort)) {
    return notify(`本地端口 ${localPort} 已被其他启用规则占用`)
  }
  const entry = {
    name,
    protocol: f.protocol || 'tcp',
    bind_addr: f.bind_addr || '0.0.0.0',
    local_port: localPort,
    remote_vip: remoteVip,
    remote_port: remotePort,
    enabled: !!f.enabled,
  }
  if (idx >= 0) list[idx] = entry
  else list.push(entry)
  fwdModal.value.saving = true
  try {
    await persistConfig({ ...status.value.config, port_forwards: list }, idx >= 0 ? `映射「${name}」已更新并生效` : `映射「${name}」已添加并生效`)
    fwdModal.value.open = false
  } catch (e) {
    notify(e.message)
  } finally {
    fwdModal.value.saving = false
  }
}

async function toggleForwardEnabled(idx) {
  const list = (status.value.config.port_forwards || []).map((r, i) => (i === idx ? { ...r, enabled: !r.enabled } : r))
  const target = list[idx]
  if (!target) return
  if (target.enabled && list.some((r, i) => i !== idx && r.enabled && Number(r.local_port) === Number(target.local_port))) {
    return notify(`本地端口 ${target.local_port} 已被其他启用规则占用`)
  }
  try {
    await persistConfig({ ...status.value.config, port_forwards: list }, target.enabled ? `已启用「${target.name}」` : `已停用「${target.name}」`)
  } catch (e) {
    notify(e.message)
  }
}

async function deleteForward(idx) {
  const target = status.value.config.port_forwards[idx]
  if (!target) return
  if (!window.confirm(`确定删除端口映射「${target.name}」(${target.local_port} → ${target.remote_vip}:${target.remote_port})？`)) return
  const list = status.value.config.port_forwards.filter((_, i) => i !== idx)
  try {
    await persistConfig({ ...status.value.config, port_forwards: list }, `已删除映射「${target.name}」`)
  } catch (e) {
    notify(e.message)
  }
}

function openAddRoute() {
  routeModal.value = { open: true, editIndex: -1, saving: false, cidr: '' }
}

function openEditRoute(idx) {
  const cidr = status.value.config.subnet_routes[idx]
  if (!cidr) return
  routeModal.value = { open: true, editIndex: idx, saving: false, cidr }
}

function closeRouteModal() {
  routeModal.value.open = false
}

async function submitRouteModal() {
  const cidr = (routeModal.value.cidr || '').trim()
  const idx = routeModal.value.editIndex
  if (!/^\d{1,3}(\.\d{1,3}){3}\/\d{1,2}$/.test(cidr)) return notify('请输入合法的 IPv4 CIDR（如 192.168.1.0/24）')
  const list = [...(status.value.config.subnet_routes || [])]
  if (list.some((r, i) => i !== idx && r === cidr)) return notify(`子网 ${cidr} 已存在`)
  if (idx >= 0) list[idx] = cidr
  else list.push(cidr)
  routeModal.value.saving = true
  try {
    await persistConfig({ ...status.value.config, subnet_routes: list }, idx >= 0 ? `子网 ${cidr} 已更新并同步` : `子网 ${cidr} 已申报并同步`)
    routeModal.value.open = false
  } catch (e) {
    notify(e.message)
  } finally {
    routeModal.value.saving = false
  }
}

async function deleteRoute(idx) {
  const cidr = status.value.config.subnet_routes[idx]
  if (!cidr) return
  if (!window.confirm(`确定删除已申报的子网路由「${cidr}」？`)) return
  const list = status.value.config.subnet_routes.filter((_, i) => i !== idx)
  try {
    await persistConfig({ ...status.value.config, subnet_routes: list }, `已删除子网 ${cidr}`)
  } catch (e) {
    notify(e.message)
  }
}

function transportLabel(t) {
  const map = {
    ipv6_direct: { text: 'IPv6 直连', cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' },
    lan_direct: { text: '局域网直连', cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' },
    udp_direct: { text: 'UDP 直连', cls: 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' },
    tcp_direct: { text: 'TCP 直连', cls: 'bg-sky-50 text-sky-700 dark:bg-sky-950 dark:text-sky-300' },
    relay: { text: 'E2EE 中转', cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950 dark:text-amber-300' },
    offline: { text: '等待打洞', cls: 'bg-slate-100 text-slate-500 dark:bg-slate-800 dark:text-slate-400' },
  }
  return map[t] || map.offline
}

function handleKeydown(e) {
  if (e.key === 'Escape') {
    fwdModal.value.open = false
    routeModal.value.open = false
  }
}

onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
  bootstrap()
  timer = setInterval(() => {
    if (authed.value) refresh()
  }, 3000)
})

onUnmounted(() => {
  window.removeEventListener('keydown', handleKeydown)
  if (timer) clearInterval(timer)
})
</script>

<template>
  <div class="min-h-screen bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
    <!-- Toast -->
    <div v-if="toast" class="fixed right-5 top-5 z-50 rounded-xl border border-indigo-200 bg-white px-4 py-2.5 text-sm font-medium text-indigo-700 shadow-lg dark:border-indigo-800 dark:bg-slate-900 dark:text-indigo-300">
      {{ toast }}
    </div>

    <!-- VIEW 0: Console Password Lock (only when console password is set & locked) -->
    <div v-if="hasConsolePassword && !authed" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-sm rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <h1 class="text-xl font-bold">控制台已锁定</h1>
            <p class="text-xs text-slate-500">请输入独立的控制台访问密码（启动终端也会显示）</p>
          </div>
        </div>
        <form @submit.prevent="doUnlockConsole" class="space-y-4">
          <input v-model="consolePwInput" type="password" placeholder="控制台访问密码" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-semibold text-white hover:bg-indigo-700 disabled:opacity-60">
            {{ loading ? '验证中...' : '解锁控制台' }}
          </button>
        </form>
      </div>
    </div>

    <!-- Risk Warning Banner when NO console password is set -->
    <div v-if="authed && !hasConsolePassword" class="border-b border-amber-200 bg-amber-50 px-4 py-2 text-xs text-amber-800 dark:border-amber-900 dark:bg-amber-950/70 dark:text-amber-200">
      <div class="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-2">
        <span class="flex items-center gap-1.5 font-medium">
          <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
          警告：当前未设置独立控制台密码，任何能访问该端口的人均可直接打开控制台！
        </span>
        <button @click="configureConsolePassword" class="rounded-lg bg-amber-600 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-amber-700">立即设置控制台密码</button>
      </div>
    </div>

    <!-- VIEW 1: Account Login -->
    <div v-if="authed && !status.logged_in" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <h1 class="text-xl font-bold">墨连 MoLian</h1>
            <p class="text-xs text-slate-500">{{ uiMeta.has_saved_account ? '控制台已锁定，请输入绑定账号密码解锁' : '登录账号后开启服务或通过 8 位房间号加入' }}</p>
          </div>
        </div>

        <form @submit.prevent="doLogin" class="space-y-4">
          <input v-model="loginForm.account" placeholder="邮箱或用户名" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <input v-model="loginForm.password" type="password" placeholder="密码" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />

          <div class="rounded-xl border border-slate-200 dark:border-slate-800">
            <button type="button" @click="showServerOpt = !showServerOpt" class="flex w-full items-center justify-between px-3.5 py-2.5 text-xs font-medium text-slate-500">
              <span>服务器设置（{{ loginForm.server_url }}）</span>
              <ChevronDown class="h-4 w-4 transition" :class="showServerOpt ? 'rotate-180' : ''" />
            </button>
            <div v-if="showServerOpt" class="space-y-2.5 border-t border-slate-200 p-3.5 dark:border-slate-800">
              <input v-model="loginForm.server_url" placeholder="信令地址" class="w-full rounded-lg border border-slate-300 bg-transparent px-3 py-1.5 font-mono text-xs dark:border-slate-700" />
              <input v-model="loginForm.stun_addr" placeholder="STUN 地址（留空自动获取）" class="w-full rounded-lg border border-slate-300 bg-transparent px-3 py-1.5 font-mono text-xs dark:border-slate-700" />
            </div>
          </div>

          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-semibold text-white transition hover:bg-indigo-700 disabled:opacity-60">
            {{ loading ? '验证中...' : (uiMeta.has_saved_account ? '解锁控制台' : '登录进入大厅') }}
          </button>
        </form>

        <div class="mt-5 flex items-center justify-between text-xs text-slate-500">
          <span>{{ uiMeta.os }}/{{ uiMeta.arch }}</span>
          <a :href="loginForm.server_url" target="_blank" rel="noopener" class="flex items-center gap-1 font-medium text-indigo-600 hover:underline">
            去服务端注册 <ExternalLink class="h-3.5 w-3.5" />
          </a>
        </div>
      </div>
    </div>

    <!-- VIEW 2: Lobby -->
    <div v-else-if="authed && status.role === 'none'" class="mx-auto max-w-4xl px-4 py-8">
      <header class="mb-6 flex items-center justify-between rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-600 font-bold text-white">墨</div>
          <div>
            <h1 class="text-lg font-bold">墨连 MoLian · 组网大厅</h1>
            <p class="text-xs text-slate-500">当前账号：{{ status.user?.username }} · 每账号绑定唯一 8 位房间号</p>
          </div>
        </div>
        <div class="flex items-center gap-2">
          <button @click="refresh" class="rounded-xl border border-slate-200 p-2 text-slate-500 hover:bg-slate-50 dark:border-slate-700"><RefreshCw class="h-4 w-4" /></button>
          <button @click="doLogout" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-3 py-2 text-xs font-medium text-slate-600 hover:bg-rose-50 hover:text-rose-600 dark:border-slate-700"><LogOut class="h-3.5 w-3.5" /> 退出</button>
        </div>
      </header>

      <div class="grid gap-5 md:grid-cols-2">
        <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
          <div class="mb-4 flex items-center gap-2.5">
            <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600 dark:bg-indigo-950 dark:text-indigo-300"><Server class="h-5 w-5" /></div>
            <div>
              <h2 class="font-bold">开启服务（成为房主）</h2>
              <p class="text-xs text-slate-500">二选一：虚拟子网(TUN) 或 端口映射(免网卡)</p>
            </div>
          </div>
          <form @submit.prevent="doCreateRoom" class="space-y-3">
            <input v-model="createForm.name" placeholder="房间/服务名称" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            <div class="grid grid-cols-2 gap-2 text-xs">
              <button type="button" @click="createForm.room_mode = 'port_forward'" :class="createForm.room_mode === 'port_forward' ? 'border-indigo-600 bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'border-slate-200 text-slate-500 dark:border-slate-700'" class="rounded-xl border px-3 py-2 font-medium transition">
                端口映射（免网卡）
              </button>
              <button type="button" @click="createForm.room_mode = 'subnet'" :class="createForm.room_mode === 'subnet' ? 'border-indigo-600 bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'border-slate-200 text-slate-500 dark:border-slate-700'" class="rounded-xl border px-3 py-2 font-medium transition">
                虚拟子网（建网卡）
              </button>
            </div>
            <div class="grid grid-cols-2 gap-2.5">
              <input v-model="createForm.cidr" placeholder="子网 10.144.0.0/24" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-xs dark:border-slate-700" />
              <input v-model="createForm.room_pin" maxlength="32" placeholder="可选密码 (1-32位)" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-xs dark:border-slate-700" />
            </div>
            <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-semibold text-white transition hover:bg-indigo-700">开启房主服务</button>
          </form>
        </div>

        <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
          <div class="mb-4 flex items-center gap-2.5">
            <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-emerald-50 text-emerald-600 dark:bg-emerald-950 dark:text-emerald-300"><LogIn class="h-5 w-5" /></div>
            <div>
              <h2 class="font-bold">通过 8 位房间号加入</h2>
              <p class="text-xs text-slate-500">仅可加入房主当前在线的房间</p>
            </div>
          </div>
          <form @submit.prevent="doJoinByCode" class="space-y-3">
            <input v-model="joinForm.room_code" maxlength="8" placeholder="8 位纯数字房间号" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-center font-mono text-lg tracking-[0.2em] outline-none focus:border-emerald-500 dark:border-slate-700" required />
            <input v-model="joinForm.room_pin" maxlength="32" placeholder="房间密码（1-32位，无密码留空）" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2 text-center font-mono text-sm dark:border-slate-700" />
            <button :disabled="loading" class="w-full rounded-xl bg-emerald-600 py-2.5 text-sm font-semibold text-white transition hover:bg-emerald-700">加入组网</button>
          </form>
        </div>
      </div>

      <div class="mt-6 rounded-2xl border border-slate-200 bg-white p-5 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <h3 class="mb-3 text-sm font-semibold">在线房间列表（仅显示房主在线）</h3>
        <div v-if="!status.networks?.length" class="py-6 text-center text-xs text-slate-400">当前没有房主在线的房间。开启服务后，其他设备即可在此看到或通过 8 位房间号加入。</div>
        <div v-else class="grid gap-3 sm:grid-cols-2">
          <div v-for="n in status.networks" :key="n.id" class="flex items-center justify-between rounded-xl border border-slate-200 p-3.5 dark:border-slate-800">
            <div>
              <div class="flex items-center gap-2 font-medium">
                <span class="h-2 w-2 rounded-full bg-emerald-500"></span>
                {{ n.name }}
                <span class="rounded bg-slate-100 px-1.5 py-0.5 text-[10px] dark:bg-slate-800">{{ n.room_mode === 'subnet' ? '子网模式' : '端口映射' }}</span>
              </div>
              <div class="mt-0.5 font-mono text-xs text-slate-500">房间号 {{ n.room_code }} · {{ n.cidr }}</div>
            </div>
            <button @click="doJoinExisting(n.id)" :disabled="loading" class="rounded-lg bg-indigo-50 px-3 py-1.5 text-xs font-medium text-indigo-600 hover:bg-indigo-100 dark:bg-indigo-950 dark:text-indigo-300">接入</button>
          </div>
        </div>
      </div>
    </div>

    <!-- VIEW 3: Connected Console (Host & Member share port_forward; Host exclusively owns subnet) -->
    <div v-else-if="authed" class="mx-auto max-w-5xl px-4 py-6">
      <header class="mb-5 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl text-lg font-bold text-white" :class="status.role === 'host' ? 'bg-indigo-600' : 'bg-emerald-600'">墨</div>
          <div>
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="text-lg font-bold">墨连 MoLian</h1>
              <span class="rounded-full px-2.5 py-0.5 text-[11px] font-semibold" :class="status.role === 'host' ? 'bg-indigo-50 text-indigo-600 dark:bg-indigo-950' : 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950'">
                {{ status.role === 'host' ? '房主模式' : '已加入组网' }}
              </span>
              <span class="rounded-full bg-slate-100 px-2.5 py-0.5 text-[11px] font-medium text-slate-600 dark:bg-slate-800 dark:text-slate-300">
                {{ status.room_mode === 'subnet' ? '虚拟子网模式' : '端口映射模式(免网卡)' }}
              </span>
              <button @click="copyRoomCode" class="flex items-center gap-1 rounded-full border border-indigo-200 bg-indigo-50/70 px-2.5 py-0.5 font-mono text-xs font-bold text-indigo-700 hover:bg-indigo-100 dark:border-indigo-800 dark:bg-indigo-950 dark:text-indigo-200">
                房间号 {{ status.room_code }} <Copy class="h-3 w-3" />
              </button>
              <button v-if="status.role === 'host'" @click="changePin" class="flex items-center gap-1 rounded-full border border-slate-200 px-2 py-0.5 text-[11px] text-slate-600 hover:bg-slate-50 dark:border-slate-700">
                <KeyRound class="h-3 w-3" /> {{ status.room_has_pin ? '修改密码' : '设房间密码' }}
              </button>
              <button @click="configureConsolePassword" class="flex items-center gap-1 rounded-full border border-slate-200 px-2 py-0.5 text-[11px] text-slate-600 hover:bg-slate-50 dark:border-slate-700">
                <Shield class="h-3 w-3" /> {{ hasConsolePassword ? '改控制台密码' : '设控制台密码' }}
              </button>
            </div>
            <div class="mt-0.5 flex flex-wrap items-center gap-2 text-xs text-slate-500">
              <span class="inline-block h-2 w-2 rounded-full" :class="status.connected ? 'bg-emerald-500' : 'bg-slate-300'"></span>
              {{ status.status_text }}
              <span v-if="status.virtual_ip" class="font-mono text-indigo-600">· {{ status.virtual_ip }}</span>
              <span v-if="status.room_mode === 'subnet'" class="rounded px-1.5 py-0.5 text-[10px] font-medium" :class="status.tun_active ? 'bg-emerald-50 text-emerald-700' : 'bg-rose-50 text-rose-700'">
                {{ status.tun_active ? 'TUN 网卡已激活' : 'TUN 未激活' }}
              </span>
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <button
            @click="toggleUnattended"
            class="rounded-xl border px-3 py-2 text-xs font-medium transition"
            :class="status.unattended_enabled ? 'border-emerald-500 bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' : 'border-slate-200 text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:text-slate-300'"
            :title="status.role === 'host' ? '启动后自动开房' : '启动立即自动重连，主动离开将自动关闭'"
          >
            {{ status.unattended_enabled ? '自动重连：开' : '自动重连：关' }}
          </button>
          <button @click="refresh" class="rounded-xl border border-slate-200 p-2.5 text-slate-500 hover:bg-slate-50 dark:border-slate-700"><RefreshCw class="h-4 w-4" /></button>
          <button @click="doLeaveRoom" class="flex items-center gap-1.5 rounded-xl bg-rose-600 px-4 py-2 text-sm font-medium text-white hover:bg-rose-700">
            <ArrowLeft class="h-4 w-4" /> {{ status.role === 'host' ? '关闭服务并返回大厅' : '断开并返回大厅' }}
          </button>
        </div>
      </header>

      <!-- Real TUN Error Banner -->
      <div v-if="status.tun_error" class="mb-5 flex items-start gap-2.5 rounded-2xl border border-rose-200 bg-rose-50 p-4 text-xs text-rose-700 dark:border-rose-900 dark:bg-rose-950/60 dark:text-rose-300">
        <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0" />
        <div>
          <div class="font-semibold">真实虚拟网卡创建失败</div>
          <div class="mt-0.5">{{ status.tun_error }}</div>
        </div>
      </div>

      <!-- Tabs (Mutually exclusive feature tab!) -->
      <div class="mb-5 flex flex-wrap gap-2">
        <button @click="tab = 'overview'" :class="tab === 'overview' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><Globe class="h-4 w-4" /> 节点与状态</button>
        <button
          v-if="status.room_mode === 'port_forward' || (status.role === 'host' && status.allow_multi_subnet)"
          @click="tab = 'mode'"
          :class="tab === 'mode' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'"
          class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"
        >
          <Network class="h-4 w-4" /> {{ status.room_mode === 'subnet' ? '多子网路由申报' : '本地端口映射' }}
        </button>
        <button v-if="status.role === 'host'" @click="tab = 'settings'" :class="tab === 'settings' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><SlidersHorizontal class="h-4 w-4" /> 高级设置</button>
        <button @click="tab = 'logs'" :class="tab === 'logs' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><Terminal class="h-4 w-4" /> 运行日志</button>
      </div>

      <!-- Overview -->
      <div v-if="tab === 'overview'" class="space-y-5">
        <div class="grid gap-4 sm:grid-cols-3">
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">本机 NAT 类型</div>
            <div class="mt-2 flex items-center gap-2">
              <span class="rounded-full px-2.5 py-0.5 text-xs font-bold" :class="natInfo(status.nat_type).cls">{{ natInfo(status.nat_type).grade }}</span>
              <span class="text-sm font-semibold">{{ natInfo(status.nat_type).label }}</span>
            </div>
            <div class="mt-1 truncate text-xs text-slate-400">STUN：{{ status.config.stun_addr || '自动发现' }}</div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">数据面加密</div>
            <div class="mt-1.5 flex items-center gap-1.5 text-sm font-bold text-emerald-600"><Shield class="h-4 w-4" /> X25519 + ChaCha20</div>
            <div class="mt-1 truncate font-mono text-[11px] text-slate-400">公钥: {{ status.public_key }}</div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">辅助中转</div>
            <div class="mt-1.5 text-lg font-bold" :class="status.relay_available ? 'text-indigo-600' : 'text-slate-500'">{{ status.relay_available ? '本房已开启' : '纯 P2P 模式' }}</div>
            <div class="mt-1 text-xs text-slate-400">服务器：{{ status.config.server_url }}</div>
          </div>
        </div>

        <div class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <div class="border-b border-slate-200 px-5 py-3 text-sm font-semibold dark:border-slate-800">组网节点列表</div>
          <table class="w-full text-left text-sm">
            <thead class="bg-slate-50 text-xs text-slate-500 dark:bg-slate-950">
              <tr><th class="px-4 py-2.5">设备</th><th class="px-4 py-2.5">虚拟 IP</th><th class="px-4 py-2.5">NAT 评级</th><th class="px-4 py-2.5">通道</th><th class="px-4 py-2.5">延迟</th></tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="p in status.peers" :key="p.device_id">
                <td class="px-4 py-3 font-medium">{{ p.name }}</td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.virtual_ip }}</td>
                <td class="px-4 py-3"><span class="rounded-full px-2 py-0.5 text-[11px] font-medium" :class="natInfo(p.nat_type).cls">{{ natInfo(p.nat_type).grade }} · {{ natInfo(p.nat_type).label }}</span></td>
                <td class="px-4 py-3"><span class="rounded-full px-2.5 py-0.5 text-xs font-medium" :class="transportLabel(p.transport).cls">{{ transportLabel(p.transport).text }}</span></td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.rtt_ms != null ? `${p.rtt_ms} ms` : '-' }}</td>
              </tr>
              <tr v-if="!status.peers.length">
                <td colspan="5" class="px-4 py-8 text-center text-sm text-slate-400">暂无其他在线节点，将 8 位房间号 <strong>{{ status.room_code }}</strong> 发给对方即可加入。</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>

      <!-- Mode-exclusive Tab: Subnet OR Port Forward (Modal per-item save) -->
      <div v-if="tab === 'mode' && status.room_mode === 'subnet'" class="rounded-2xl border border-slate-200 bg-white p-5 space-y-4 dark:border-slate-800 dark:bg-slate-900">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 class="font-semibold">子网路由申报（房主专属 · 同步广播至所有加入方）</h3>
            <p class="mt-0.5 text-xs text-slate-500">每条子网通过弹窗单独添加/编辑并立即同步至服务端，自动触发虚拟网卡激活。</p>
          </div>
          <button @click="openAddRoute" class="flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white transition hover:bg-indigo-700">
            <Plus class="h-4 w-4" /> 申报子网
          </button>
        </div>
        <div v-if="!status.config.subnet_routes?.length" class="rounded-xl border border-dashed border-slate-200 py-10 text-center text-xs text-slate-400 dark:border-slate-800">
          暂未申报子网路由，点击右上角「申报子网」添加。
        </div>
        <div v-else class="space-y-2 text-xs">
          <div v-for="(r, idx) in status.config.subnet_routes" :key="r" class="flex flex-wrap items-center justify-between gap-2 rounded-xl bg-slate-50 px-4 py-3 dark:bg-slate-800">
            <div class="flex items-center gap-2.5">
              <Network class="h-4 w-4 text-indigo-500" />
              <span class="font-mono text-sm font-medium">{{ r }}</span>
            </div>
            <div class="flex items-center gap-2">
              <button @click="openEditRoute(idx)" class="flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-slate-600 hover:bg-slate-100 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300">
                <Pencil class="h-3.5 w-3.5" /> 编辑
              </button>
              <button @click="deleteRoute(idx)" class="flex items-center gap-1 rounded-lg bg-rose-50 px-2.5 py-1 text-rose-600 hover:bg-rose-100 dark:bg-rose-950 dark:text-rose-300">
                <Trash2 class="h-3.5 w-3.5" /> 删除
              </button>
            </div>
          </div>
        </div>
      </div>

      <div v-if="tab === 'mode' && status.room_mode === 'port_forward'" class="rounded-2xl border border-slate-200 bg-white p-5 space-y-4 dark:border-slate-800 dark:bg-slate-900">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 class="font-semibold">P2P 加密 TCP 端口映射（房主与加入方均可用 · 免网卡）</h3>
            <p class="mt-0.5 text-xs text-slate-500">每条规则通过弹窗单独保存并立即生效，经 X25519 + ChaCha20-Poly1305 隧道直达对端目标端口。</p>
          </div>
          <button @click="openAddForward" class="flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white transition hover:bg-indigo-700">
            <Plus class="h-4 w-4" /> 新增映射
          </button>
        </div>
        <div v-if="!status.config.port_forwards?.length" class="rounded-xl border border-dashed border-slate-200 py-10 text-center text-xs text-slate-400 dark:border-slate-800">
          暂无端口映射规则，点击右上角「新增映射」添加。
        </div>
        <div v-else class="space-y-2 text-xs">
          <div v-for="(f, idx) in status.config.port_forwards" :key="idx" class="flex flex-wrap items-center justify-between gap-3 rounded-xl bg-slate-50 px-4 py-3 dark:bg-slate-800">
            <div class="flex flex-wrap items-center gap-2.5">
              <span class="text-sm font-semibold">{{ f.name }}</span>
              <span class="rounded bg-slate-200/70 px-1.5 py-0.5 font-mono text-[10px] uppercase text-slate-600 dark:bg-slate-700 dark:text-slate-300">{{ f.protocol || 'tcp' }}</span>
              <span class="font-mono text-slate-600 dark:text-slate-300">{{ f.bind_addr || '0.0.0.0' }}:{{ f.local_port }} → [{{ f.remote_vip }}]:{{ f.remote_port }}</span>
              <span v-if="!f.enabled" class="rounded-full bg-slate-200 px-2 py-0.5 text-[10px] font-medium text-slate-600 dark:bg-slate-700 dark:text-slate-300">已停用</span>
              <span v-else-if="forwardStatusFor(f)?.active" class="rounded-full bg-emerald-50 px-2 py-0.5 text-[10px] font-medium text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300">监听中</span>
              <span v-else-if="forwardStatusFor(f)?.error" class="rounded-full bg-rose-50 px-2 py-0.5 text-[10px] font-medium text-rose-700 dark:bg-rose-950 dark:text-rose-300">失败：{{ forwardStatusFor(f).error }}</span>
            </div>
            <div class="flex items-center gap-2">
              <button @click="toggleForwardEnabled(idx)" :class="f.enabled ? 'border-slate-200 bg-white text-slate-600 hover:bg-slate-100 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300' : 'border-emerald-200 bg-emerald-50 text-emerald-700 hover:bg-emerald-100 dark:border-emerald-900 dark:bg-emerald-950 dark:text-emerald-300'" class="rounded-lg border px-2.5 py-1">
                {{ f.enabled ? '停用' : '启用' }}
              </button>
              <button @click="openEditForward(idx)" class="flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-slate-600 hover:bg-slate-100 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-300">
                <Pencil class="h-3.5 w-3.5" /> 编辑
              </button>
              <button @click="deleteForward(idx)" class="flex items-center gap-1 rounded-lg bg-rose-50 px-2.5 py-1 text-rose-600 hover:bg-rose-100 dark:bg-rose-950 dark:text-rose-300">
                <Trash2 class="h-3.5 w-3.5" /> 删除
              </button>
            </div>
          </div>
        </div>
      </div>

      <!-- Host Advanced Settings -->
      <div v-if="tab === 'settings'" class="rounded-2xl border border-slate-200 bg-white p-6 space-y-4 dark:border-slate-800 dark:bg-slate-900">
        <div class="grid gap-4 sm:grid-cols-2">
          <div>
            <label class="mb-1 block text-xs text-slate-500">本机设备名称</label>
            <input v-model="status.config.device_name" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">传输协议偏好</label>
            <select v-model="status.config.preference" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700">
              <option value="auto">自动（优先 IPv6/UDP，必要时 TCP）</option>
              <option value="udp_only">仅 UDP</option>
              <option value="tcp_only">仅 TCP</option>
            </select>
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">虚拟网卡 MTU（默认 1400）</label>
            <input v-model.number="status.config.mtu" type="number" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
          </div>
        </div>
        <button @click="saveConfig" class="rounded-xl bg-indigo-600 px-5 py-2 text-sm font-medium text-white hover:bg-indigo-700">保存高级配置</button>
      </div>

      <!-- Logs -->
      <div v-if="tab === 'logs'" class="rounded-2xl border border-slate-200 bg-slate-950 p-4 font-mono text-xs text-emerald-400">
        <div v-if="!logs.length" class="text-slate-500">暂无日志输出...</div>
        <div v-for="(line, i) in logs" :key="i" class="leading-relaxed">{{ line }}</div>
      </div>
    </div>

    <!-- Port Forward Modal -->
    <div v-if="fwdModal.open" @click.self="closeForwardModal" class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/50 p-4 backdrop-blur-xs">
      <div class="w-full max-w-lg rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-4 flex items-center justify-between">
          <h3 class="text-base font-bold">{{ fwdModal.editIndex >= 0 ? '编辑端口映射' : '新增端口映射' }}</h3>
          <button @click="closeForwardModal" class="rounded-lg p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-600 dark:hover:bg-slate-800">
            <X class="h-4 w-4" />
          </button>
        </div>
        <form @submit.prevent="submitForwardModal" class="space-y-4">
          <div class="grid gap-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block text-xs text-slate-500">规则名称</label>
              <input v-model="fwdModal.form.name" placeholder="如：NAS / Nginx / SSH" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            </div>
            <div>
              <label class="mb-1 block text-xs text-slate-500">监听范围</label>
              <select v-model="fwdModal.form.bind_addr" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700">
                <option value="0.0.0.0">0.0.0.0（允许局域网）</option>
                <option value="127.0.0.1">127.0.0.1（仅本机）</option>
              </select>
            </div>
            <div>
              <label class="mb-1 block text-xs text-slate-500">协议</label>
              <select v-model="fwdModal.form.protocol" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700">
                <option value="tcp">TCP</option>
              </select>
            </div>
            <div>
              <label class="mb-1 block text-xs text-slate-500">本地监听端口</label>
              <input v-model.number="fwdModal.form.local_port" type="number" min="1" max="65535" placeholder="18080" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            </div>
            <div>
              <label class="mb-1 block text-xs text-slate-500">对端虚拟 IP</label>
              <input v-model="fwdModal.form.remote_vip" placeholder="10.144.0.1" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            </div>
            <div>
              <label class="mb-1 block text-xs text-slate-500">远端目标端口</label>
              <input v-model.number="fwdModal.form.remote_port" type="number" min="1" max="65535" placeholder="80" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            </div>
          </div>
          <div v-if="status.peers?.length" class="space-y-1.5">
            <div class="text-[11px] text-slate-500">点击快速填入在线对端：</div>
            <div class="flex flex-wrap gap-1.5">
              <button
                v-for="p in status.peers"
                :key="p.device_id"
                type="button"
                @click="fwdModal.form.remote_vip = p.virtual_ip"
                :class="fwdModal.form.remote_vip === p.virtual_ip ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'border-slate-200 text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:text-slate-300'"
                class="rounded-lg border px-2.5 py-1 font-mono text-[11px]"
              >
                {{ p.name }} · {{ p.virtual_ip }}
              </button>
            </div>
          </div>
          <label class="flex items-center gap-2 text-xs text-slate-600 dark:text-slate-300">
            <input v-model="fwdModal.form.enabled" type="checkbox" class="h-4 w-4 rounded border-slate-300 text-indigo-600 focus:ring-indigo-500" />
            保存后立即启用此映射
          </label>
          <div class="flex items-center justify-end gap-2.5 pt-2">
            <button type="button" @click="closeForwardModal" class="rounded-xl border border-slate-200 px-4 py-2 text-sm text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:text-slate-300">取消</button>
            <button type="submit" :disabled="fwdModal.saving" class="rounded-xl bg-indigo-600 px-5 py-2 text-sm font-medium text-white hover:bg-indigo-700 disabled:opacity-60">
              {{ fwdModal.saving ? '保存中...' : '保存并生效' }}
            </button>
          </div>
        </form>
      </div>
    </div>

    <!-- Subnet Route Modal -->
    <div v-if="routeModal.open" @click.self="closeRouteModal" class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/50 p-4 backdrop-blur-xs">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-4 flex items-center justify-between">
          <h3 class="text-base font-bold">{{ routeModal.editIndex >= 0 ? '编辑子网路由' : '申报子网路由' }}</h3>
          <button @click="closeRouteModal" class="rounded-lg p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-600 dark:hover:bg-slate-800">
            <X class="h-4 w-4" />
          </button>
        </div>
        <form @submit.prevent="submitRouteModal" class="space-y-4">
          <div>
            <label class="mb-1 block text-xs text-slate-500">子网 CIDR（IPv4）</label>
            <input v-model="routeModal.cidr" placeholder="例如：192.168.1.0/24" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 font-mono text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            <p class="mt-1.5 text-[11px] text-slate-400">保存后将立即同步至服务端，并触发本机与所有加入方创建虚拟网卡。</p>
          </div>
          <div class="flex items-center justify-end gap-2.5 pt-2">
            <button type="button" @click="closeRouteModal" class="rounded-xl border border-slate-200 px-4 py-2 text-sm text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:text-slate-300">取消</button>
            <button type="submit" :disabled="routeModal.saving" class="rounded-xl bg-indigo-600 px-5 py-2 text-sm font-medium text-white hover:bg-indigo-700 disabled:opacity-60">
              {{ routeModal.saving ? '同步中...' : '保存并同步' }}
            </button>
          </div>
        </form>
      </div>
    </div>
  </div>
</template>
