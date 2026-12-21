<script setup>
import { ref, onMounted, computed } from 'vue'
import {
  LayoutDashboard,
  Laptop,
  Radio,
  Settings,
  ShieldCheck,
  Users,
  LogOut,
  CheckCircle2,
  XCircle,
  Ban,
  Mail,
  RefreshCw,
  Trash2,
  Shield,
  Zap,
  Globe,
  Cpu,
  ArrowRight,
  Monitor,
  Smartphone,
  Router as RouterIcon,
} from 'lucide-vue-next'

const token = ref(localStorage.getItem('molian_server_token') || '')
const user = ref(null)
const pubInfo = ref({
  server_mode: 'self_hosted',
  relay_allowed: false,
  allow_register: true,
  require_email_verify: false,
  stun_host: '',
  stun_port: 3478,
  needs_setup: false,
})

// landing | auth | console
const view = ref('landing')
const tab = ref('dashboard')
const authMode = ref('login')
const toast = ref('')
const loading = ref(false)

const setupForm = ref({ setup_token: '', email: '', username: '', password: '' })
const loginForm = ref({ account: '', password: '' })
const regForm = ref({ email: '', username: '', password: '', code: '' })

const stats = ref({
  server_mode: 'self_hosted',
  relay_allowed: false,
  total_users: 0,
  total_networks: 0,
  total_devices: 0,
  pending_devices: 0,
  online_devices: 0,
  relay_bytes_total: 0,
  nat_distribution: {},
})
const devices = ref([])
const rooms = ref([])
const users = ref([])
const logs = ref([])
const settings = ref({
  server_mode: 'self_hosted',
  allow_relay: false,
  default_allow_multi_subnet: false,
  allow_register: true,
  require_email_verify: false,
  default_network_cidr: '10.144.0.0/24',
  relay_rate_limit_kbps: 0,
  smtp_host: '',
  smtp_port: 465,
  smtp_username: '',
  smtp_password: '',
  smtp_from: '',
  smtp_tls: true,
})
const testEmail = ref('')

const isPublic = computed(() => pubInfo.value.server_mode === 'public')
const isAdmin = computed(() => user.value?.role === 'admin')

function notify(msg) {
  toast.value = msg
  setTimeout(() => {
    if (toast.value === msg) toast.value = ''
  }, 3500)
}

async function api(path, opts = {}) {
  const headers = { 'Content-Type': 'application/json', ...(opts.headers || {}) }
  if (token.value) headers.Authorization = `Bearer ${token.value}`
  const res = await fetch(path, { ...opts, headers })
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new Error(data.error || `请求失败 (${res.status})`)
  return data
}

function formatBytes(bytes) {
  if (!bytes) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let i = 0
  let v = bytes
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v.toFixed(1)} ${units[i]}`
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

async function loadPublicInfo() {
  try {
    pubInfo.value = await api('/api/public/info')
  } catch (e) {
    notify(e.message)
  }
}

async function loadAll() {
  if (!token.value) return
  try {
    user.value = await api('/api/auth/me')
    const [devs] = await Promise.all([api('/api/devices')])
    devices.value = devs
    if (user.value.role === 'admin') {
      const [st, nets, s, u, l] = await Promise.all([
        api('/api/dashboard/stats'),
        api('/api/networks'),
        api('/api/admin/settings'),
        api('/api/admin/users'),
        api('/api/admin/audit-logs'),
      ])
      stats.value = st
      rooms.value = nets
      settings.value = s
      users.value = u
      logs.value = l
    }
  } catch {
    token.value = ''
    localStorage.removeItem('molian_server_token')
    user.value = null
  }
}

function openAuth(mode = 'login') {
  authMode.value = mode
  view.value = 'auth'
}

function enterConsole() {
  if (user.value) {
    view.value = 'console'
  } else {
    openAuth('login')
  }
}

async function doSetup() {
  loading.value = true
  try {
    const res = await api('/api/setup', { method: 'POST', body: JSON.stringify(setupForm.value) })
    token.value = res.token
    localStorage.setItem('molian_server_token', res.token)
    pubInfo.value.needs_setup = false
    notify('管理员初始化成功')
    await loadAll()
    view.value = 'console'
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function doLogin() {
  loading.value = true
  try {
    const res = await api('/api/auth/login', { method: 'POST', body: JSON.stringify(loginForm.value) })
    token.value = res.token
    localStorage.setItem('molian_server_token', res.token)
    notify('登录成功')
    await loadAll()
    view.value = 'console'
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function sendRegCode() {
  if (!regForm.value.email) return notify('请先填写邮箱')
  try {
    await api('/api/auth/send-code', {
      method: 'POST',
      body: JSON.stringify({ email: regForm.value.email, purpose: 'register' }),
    })
    notify('验证码已发送，请查收邮箱')
  } catch (e) {
    notify(e.message)
  }
}

async function doRegister() {
  loading.value = true
  try {
    const res = await api('/api/auth/register', { method: 'POST', body: JSON.stringify(regForm.value) })
    token.value = res.token
    localStorage.setItem('molian_server_token', res.token)
    notify('注册并登录成功')
    await loadAll()
    view.value = 'console'
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

function logout() {
  token.value = ''
  user.value = null
  localStorage.removeItem('molian_server_token')
  view.value = 'landing'
}

async function approve(deviceId, status) {
  try {
    await api(`/api/devices/${deviceId}/approve`, {
      method: 'POST',
      body: JSON.stringify({ status }),
    })
    notify('审批状态已更新')
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

const deviceSearch = ref('')
const deviceFilter = ref('all')
const expandedMachines = ref({})

const groupedDevices = computed(() => {
  const map = new Map()
  for (const d of devices.value || []) {
    const key = d.machine_id && d.machine_id.trim() ? d.machine_id.trim() : `legacy:${d.name}|${d.os}|${d.arch}`
    if (!map.has(key)) {
      map.set(key, {
        key,
        machine_id: d.machine_id || '',
        name: d.name,
        os: d.os,
        arch: d.arch,
        online: false,
        machine_banned: !!d.machine_banned,
        ip_banned: !!d.ip_banned,
        block_multi_connect: !!d.block_multi_connect,
        last_public_ip: d.last_public_ip || '',
        ui_ports: new Set(),
        virtual_ips: [],
        last_nat_type: d.last_nat_type || 'unknown',
        items: [],
      })
    }
    const g = map.get(key)
    g.items.push(d)
    if (d.online) g.online = true
    if (d.machine_banned) g.machine_banned = true
    if (d.ip_banned) g.ip_banned = true
    if (d.block_multi_connect) g.block_multi_connect = true
    if (d.last_public_ip && !g.last_public_ip) g.last_public_ip = d.last_public_ip
    if (d.ui_port > 0) g.ui_ports.add(d.ui_port)
    if (d.virtual_ip && !g.virtual_ips.includes(d.virtual_ip)) g.virtual_ips.push(d.virtual_ip)
    if (d.online) g.last_nat_type = d.last_nat_type
  }
  const q = deviceSearch.value.trim().toLowerCase()
  const f = deviceFilter.value
  return Array.from(map.values())
    .map(g => ({ ...g, ui_ports_list: Array.from(g.ui_ports).sort((a, b) => a - b) }))
    .filter(g => {
      if (f === 'online' && !g.online) return false
      if (f === 'machine_banned' && !g.machine_banned) return false
      if (f === 'ip_banned' && !g.ip_banned) return false
      if (f === 'multi_blocked' && !g.block_multi_connect) return false
      if (f === 'pending' && !g.items.some(i => i.approval_status === 'pending')) return false
      if (!q) return true
      const hay = [
        g.machine_id,
        g.name,
        g.os,
        g.arch,
        g.last_public_ip,
        ...g.virtual_ips,
        ...g.ui_ports_list.map(String),
        g.machine_banned ? '封禁 机器封禁 banned' : '',
        g.ip_banned ? 'ip封禁 banned' : '',
      ].join(' ').toLowerCase()
      return hay.includes(q)
    })
})

function toggleExpandMachine(key) {
  expandedMachines.value[key] = !expandedMachines.value[key]
}

async function toggleBanMachine(g) {
  if (!g.machine_id) return notify('该旧记录尚无机器码，请客户端升级后重连')
  const next = !g.machine_banned
  try {
    await api('/api/admin/bans/machine', {
      method: 'POST',
      body: JSON.stringify({ machine_id: g.machine_id, banned: next, reason: next ? '管理员后台封禁' : '' }),
    })
    notify(next ? `已封禁机器码 ${g.machine_id}` : `已解封机器码 ${g.machine_id}`)
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function toggleBanIp(g) {
  if (!g.last_public_ip) return notify('暂无该机器公网来源 IP')
  const next = !g.ip_banned
  try {
    await api('/api/admin/bans/ip', {
      method: 'POST',
      body: JSON.stringify({ ip: g.last_public_ip, banned: next, reason: next ? '管理员后台封禁' : '' }),
    })
    notify(next ? `已封禁 IP ${g.last_public_ip}` : `已解封 IP ${g.last_public_ip}`)
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function toggleMultiConnect(g) {
  if (!g.machine_id) return notify('该旧记录尚无机器码，请客户端升级后重连')
  const next = !g.block_multi_connect
  try {
    await api(`/api/admin/machines/${encodeURIComponent(g.machine_id)}/policy`, {
      method: 'PATCH',
      body: JSON.stringify({ block_multi_connect: next }),
    })
    notify(next ? `已禁止机器 ${g.machine_id} 多开` : `已允许机器 ${g.machine_id} 多开`)
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function bindIp(dev) {
  const ip = window.prompt('请输入要绑定的固定虚拟 IP', dev.virtual_ip)
  if (!ip) return
  try {
    await api(`/api/devices/${dev.id}/ip`, {
      method: 'PATCH',
      body: JSON.stringify({ virtual_ip: ip, is_fixed_ip: true }),
    })
    notify('固定虚拟 IP 已更新')
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function deleteRoom(room) {
  if (!window.confirm(`确定删除房间「${room.name}」(房间号 ${room.room_code})？该房间内设备连接将被清理。`)) return
  try {
    await api(`/api/admin/rooms/${room.id}`, { method: 'DELETE' })
    notify('房间已删除')
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function toggleRoomRelay(room) {
  const next = !room.allow_relay
  try {
    await api(`/api/admin/rooms/${room.id}/relay`, {
      method: 'PATCH',
      body: JSON.stringify({ allow_relay: next }),
    })
    room.allow_relay = next
    notify(next ? `已为房间 ${room.room_code} 开启辅助中转` : `已关闭房间 ${room.room_code} 辅助中转`)
  } catch (e) {
    notify(e.message)
  }
}

async function toggleRoomMultiSubnet(room) {
  const next = !room.allow_multi_subnet
  try {
    await api(`/api/admin/rooms/${room.id}/multi-subnet`, {
      method: 'PATCH',
      body: JSON.stringify({ allow_multi_subnet: next }),
    })
    room.allow_multi_subnet = next
    notify(next ? `已为房间 ${room.room_code} 开启多子网申报` : `已关闭房间 ${room.room_code} 多子网申报`)
  } catch (e) {
    notify(e.message)
  }
}

async function saveSettings() {
  try {
    await api('/api/admin/settings', { method: 'PUT', body: JSON.stringify(settings.value) })
    notify('系统设置已保存')
    await loadPublicInfo()
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function sendTestSmtp() {
  if (!testEmail.value) return notify('请填写测试收件邮箱')
  try {
    await api('/api/admin/settings/test-smtp', {
      method: 'POST',
      body: JSON.stringify({ to_email: testEmail.value }),
    })
    notify('测试邮件发送成功')
  } catch (e) {
    notify(e.message)
  }
}

onMounted(async () => {
  await loadPublicInfo()
  if (token.value) await loadAll()
})
</script>

<template>
  <div class="min-h-screen bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
    <!-- Toast -->
    <div
      v-if="toast"
      class="fixed right-5 top-5 z-50 rounded-xl border border-indigo-200 bg-white px-4 py-2.5 text-sm font-medium text-indigo-700 shadow-lg dark:border-indigo-800 dark:bg-slate-900 dark:text-indigo-300"
    >
      {{ toast }}
    </div>

    <!-- Setup Screen (first run only) -->
    <div v-if="pubInfo.needs_setup" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center gap-3">
          <div class="flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <h1 class="text-xl font-bold">墨连服务端初始化</h1>
            <p class="text-xs text-slate-500">请从服务端启动日志中复制 Setup Token</p>
          </div>
        </div>
        <form @submit.prevent="doSetup" class="space-y-4">
          <input v-model="setupForm.setup_token" placeholder="Setup Token" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <input v-model="setupForm.email" type="email" placeholder="管理员邮箱" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <input v-model="setupForm.username" placeholder="管理员用户名" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <input v-model="setupForm.password" type="password" placeholder="密码（至少 8 位）" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-medium text-white transition hover:bg-indigo-700">完成初始化并进入面板</button>
        </form>
      </div>
    </div>

    <!-- Official Landing Page -->
    <div v-else-if="view === 'landing'" class="min-h-screen flex flex-col">
      <header class="sticky top-0 z-30 border-b border-slate-200/80 bg-white/80 backdrop-blur dark:border-slate-800/80 dark:bg-slate-950/80">
        <div class="mx-auto flex max-w-6xl items-center justify-between px-6 py-3.5">
          <div class="flex items-center gap-3">
            <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-600 text-base font-bold text-white shadow-sm">墨</div>
            <div class="flex items-center gap-2.5">
              <span class="text-lg font-bold tracking-tight">墨连 MoLian</span>
              <span
                class="hidden rounded-full px-2.5 py-0.5 text-[11px] font-medium sm:inline-block"
                :class="isPublic ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' : 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300'"
              >
                {{ isPublic ? '公共纯 P2P 节点' : '自建节点' }}
              </span>
            </div>
          </div>

          <div class="flex items-center gap-3">
            <a href="https://github.com/moyefu/natrce" target="_blank" rel="noopener" class="hidden text-sm text-slate-500 hover:text-slate-900 dark:hover:text-slate-200 sm:inline-block">GitHub</a>
            <button
              v-if="user"
              @click="enterConsole"
              class="flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white shadow-sm transition hover:bg-indigo-700"
            >
              进入控制台 <ArrowRight class="h-4 w-4" />
            </button>
            <button
              v-else
              @click="openAuth('login')"
              class="rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white shadow-sm transition hover:bg-indigo-700"
            >
              登录 / 注册
            </button>
          </div>
        </div>
      </header>

      <main class="flex-1">
        <!-- Hero -->
        <section class="relative overflow-hidden py-20 sm:py-28">
          <div class="mx-auto max-w-4xl px-6 text-center">
            <div class="mb-5 inline-flex items-center gap-2 rounded-full border border-indigo-200 bg-indigo-50/70 px-3.5 py-1 text-xs font-medium text-indigo-700 dark:border-indigo-900 dark:bg-indigo-950/60 dark:text-indigo-300">
              <Zap class="h-3.5 w-3.5" /> P2P 优先 · 虚拟网卡直连 · 端到端零知识加密
            </div>
            <h1 class="text-4xl font-extrabold tracking-tight sm:text-5xl">
              一键内网穿透，<br class="sm:hidden" />让两台设备真正 <span class="text-indigo-600">P2P 直连</span>
            </h1>
            <p class="mx-auto mt-6 max-w-2xl text-base leading-relaxed text-slate-600 dark:text-slate-400">
              墨连（MoLian）通过最新的 P2P 打洞算法实现两点直连，无需依赖第三方流量中转；在双方均无公网 IP 与 IPv6 的情况下，仍可满足包括对称型 NAT 在内的大多数连接需求。采用 TCP / UDP 双协议与端到端加密，低延迟、高隐私，适用于家庭摄像头直连、NAS 访问、远程控制与游戏联机串流。
            </p>
            <div class="mt-9 flex flex-wrap items-center justify-center gap-3.5">
              <button
                @click="user ? enterConsole() : openAuth(pubInfo.allow_register ? 'register' : 'login')"
                class="flex items-center gap-2 rounded-xl bg-indigo-600 px-6 py-3 text-sm font-semibold text-white shadow-sm transition hover:bg-indigo-700"
              >
                {{ user ? '进入控制台' : (pubInfo.allow_register ? '立即注册账号' : '登录账号') }}
                <ArrowRight class="h-4 w-4" />
              </button>
              <a
                href="https://github.com/moyefu/natrce/releases"
                target="_blank"
                rel="noopener"
                class="rounded-xl border border-slate-300 bg-white px-6 py-3 text-sm font-semibold text-slate-700 transition hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200"
              >
                下载客户端
              </a>
            </div>
          </div>
        </section>

        <!-- Features -->
        <section class="mx-auto max-w-6xl px-6 pb-16">
          <div class="grid gap-5 md:grid-cols-3">
            <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
              <div class="mb-4 flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600 dark:bg-indigo-950 dark:text-indigo-300"><Zap class="h-5 w-5" /></div>
              <h3 class="font-bold">真 P2P 直连 · 无中转成本</h3>
              <p class="mt-2 text-sm leading-relaxed text-slate-500 dark:text-slate-400">
                数据传输直接走双方设备之间，跑满宽带上行，降低延迟与服务器带宽开销；自建服务端还支持按需开启辅助中转兜底。
              </p>
            </div>
            <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
              <div class="mb-4 flex h-10 w-10 items-center justify-center rounded-xl bg-emerald-50 text-emerald-600 dark:bg-emerald-950 dark:text-emerald-300"><Shield class="h-5 w-5" /></div>
              <h3 class="font-bold">端到端加密 · 零知识传输</h3>
              <p class="mt-2 text-sm leading-relaxed text-slate-500 dark:text-slate-400">
                采用 X25519 密钥交换与 ChaCha20-Poly1305 AEAD 加密并内置防重放窗口，即便经过自建中转服务器也无法解密数据。
              </p>
            </div>
            <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
              <div class="mb-4 flex h-10 w-10 items-center justify-center rounded-xl bg-sky-50 text-sky-600 dark:bg-sky-950 dark:text-sky-300"><Globe class="h-5 w-5" /></div>
              <h3 class="font-bold">房间号组网 · 极简跨端体验</h3>
              <p class="mt-2 text-sm leading-relaxed text-slate-500 dark:text-slate-400">
                任意客户端创建服务即可生成固定 6 位数字房间号（可选 4 位密码），同账号自动发现接入，轻松暴露摄像头与 NAS 内网段。
              </p>
            </div>
          </div>
        </section>

        <!-- Platforms -->
        <section class="mx-auto max-w-6xl px-6 pb-20">
          <div class="rounded-2xl border border-slate-200 bg-white p-6 text-center dark:border-slate-800 dark:bg-slate-900">
            <div class="mb-4 text-xs font-semibold uppercase tracking-wider text-slate-400">全平台轻量兼容 · 单二进制开箱即用</div>
            <div class="flex flex-wrap items-center justify-center gap-6 text-sm text-slate-600 dark:text-slate-300">
              <span class="flex items-center gap-2"><Monitor class="h-4 w-4 text-indigo-600" /> Windows</span>
              <span class="flex items-center gap-2"><Cpu class="h-4 w-4 text-indigo-600" /> Linux / ARM / x86</span>
              <span class="flex items-center gap-2"><RouterIcon class="h-4 w-4 text-indigo-600" /> OpenWrt / MIPS 路由器</span>
              <span class="flex items-center gap-2"><Monitor class="h-4 w-4 text-indigo-600" /> macOS</span>
              <span class="flex items-center gap-2"><Smartphone class="h-4 w-4 text-indigo-600" /> Android（规划中）</span>
            </div>
          </div>
        </section>
      </main>

      <footer class="border-t border-slate-200 py-6 text-center text-xs text-slate-400 dark:border-slate-800">
        墨连 MoLian · 模式：{{ pubInfo.server_mode }}
        <span v-if="pubInfo.stun_host"> · STUN: {{ pubInfo.stun_host }}:{{ pubInfo.stun_port }}</span>
      </footer>
    </div>

    <!-- Auth Screen -->
    <div v-else-if="view === 'auth'" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center justify-between">
          <button @click="view = 'landing'" class="flex items-center gap-3 text-left">
            <div class="flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
            <div>
              <h1 class="text-xl font-bold">墨连 MoLian</h1>
              <p class="text-xs text-slate-500">返回首页</p>
            </div>
          </button>
          <span
            class="rounded-full px-2.5 py-1 text-xs font-medium"
            :class="isPublic ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300' : 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300'"
          >
            {{ isPublic ? '公共纯 P2P' : '自建模式' }}
          </span>
        </div>

        <div class="mb-5 grid grid-cols-2 rounded-xl bg-slate-100 p-1 text-sm dark:bg-slate-800">
          <button @click="authMode = 'login'" :class="authMode === 'login' ? 'bg-white shadow-sm dark:bg-slate-900' : 'text-slate-500'" class="rounded-lg py-1.5 font-medium transition">登录</button>
          <button v-if="pubInfo.allow_register" @click="authMode = 'register'" :class="authMode === 'register' ? 'bg-white shadow-sm dark:bg-slate-900' : 'text-slate-500'" class="rounded-lg py-1.5 font-medium transition">注册账号</button>
        </div>

        <form v-if="authMode === 'login'" @submit.prevent="doLogin" class="space-y-4">
          <input v-model="loginForm.account" placeholder="邮箱或用户名" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <input v-model="loginForm.password" type="password" placeholder="密码" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-medium text-white transition hover:bg-indigo-700">登录控制台</button>
        </form>

        <form v-else @submit.prevent="doRegister" class="space-y-4">
          <input v-model="regForm.email" type="email" placeholder="邮箱地址" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <div v-if="pubInfo.require_email_verify" class="flex gap-2">
            <input v-model="regForm.code" placeholder="邮箱验证码" class="flex-1 rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            <button type="button" @click="sendRegCode" class="rounded-xl border border-indigo-600 px-3.5 text-xs font-medium text-indigo-600 hover:bg-indigo-50 dark:hover:bg-indigo-950">发送验证码</button>
          </div>
          <input v-model="regForm.username" placeholder="用户名" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <input v-model="regForm.password" type="password" placeholder="密码（至少 8 位）" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-medium text-white transition hover:bg-indigo-700">立即注册</button>
        </form>
      </div>
    </div>

    <!-- Normal User Account & Client Guide View -->
    <div v-else-if="view === 'console' && !isAdmin" class="mx-auto max-w-3xl px-4 py-10">
      <header class="mb-6 flex items-center justify-between rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <button @click="view = 'landing'" class="flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-600 font-bold text-white">墨</button>
          <div>
            <h1 class="font-bold">欢迎，{{ user?.username }}</h1>
            <p class="text-xs text-slate-500">{{ user?.email }}</p>
          </div>
        </div>
        <div class="flex items-center gap-2">
          <button @click="view = 'landing'" class="rounded-xl border border-slate-200 px-3 py-1.5 text-xs hover:bg-slate-50 dark:border-slate-700">官网首页</button>
          <button @click="logout" class="flex items-center gap-1 rounded-xl border border-slate-200 px-3 py-1.5 text-xs text-rose-600 hover:bg-rose-50 dark:border-slate-700"><LogOut class="h-3.5 w-3.5" /> 退出</button>
        </div>
      </header>

      <div class="mb-6 rounded-2xl border border-indigo-200 bg-indigo-50/70 p-6 dark:border-indigo-900 dark:bg-indigo-950/50">
        <h2 class="text-base font-bold text-indigo-900 dark:text-indigo-200">请使用「墨连客户端」创建服务或加入组网</h2>
        <p class="mt-1.5 text-sm text-indigo-700/80 dark:text-indigo-300/80">
          所有子网创建、6 位数字房间号管理、子网申报与端口映射均在客户端完成。打开客户端后使用当前账号登录即可开始使用。
        </p>
        <div class="mt-4 flex flex-wrap gap-3">
          <a href="https://github.com/moyefu/natrce/releases" target="_blank" rel="noopener" class="rounded-xl bg-indigo-600 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-700">下载客户端</a>
        </div>
      </div>

      <div class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
        <div class="border-b border-slate-200 px-5 py-3 text-sm font-semibold dark:border-slate-800">我的设备（只读）</div>
        <table class="w-full text-left text-sm">
          <thead class="bg-slate-50 text-xs text-slate-500 dark:bg-slate-950">
            <tr><th class="px-4 py-2.5">设备</th><th class="px-4 py-2.5">平台</th><th class="px-4 py-2.5">虚拟 IP</th><th class="px-4 py-2.5">状态</th></tr>
          </thead>
          <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
            <tr v-for="d in devices" :key="d.id">
              <td class="px-4 py-3 font-medium">
                <span class="mr-2 inline-block h-2 w-2 rounded-full" :class="d.online ? 'bg-emerald-500' : 'bg-slate-300'"></span>
                {{ d.name }}
              </td>
              <td class="px-4 py-3 text-xs text-slate-500">{{ d.os }}/{{ d.arch }}</td>
              <td class="px-4 py-3 font-mono text-xs">{{ d.virtual_ip }}</td>
              <td class="px-4 py-3 text-xs">{{ d.online ? '在线' : '离线' }}</td>
            </tr>
            <tr v-if="!devices.length"><td colspan="4" class="px-4 py-8 text-center text-xs text-slate-400">暂无设备，请打开客户端登录绑定</td></tr>
          </tbody>
        </table>
      </div>
    </div>

    <!-- Admin Operations Console -->
    <div v-else class="flex min-h-screen">
      <aside class="w-60 shrink-0 border-r border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
        <button @click="view = 'landing'" class="mb-6 flex w-full items-center gap-3 px-2 text-left">
          <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-600 font-bold text-white">墨</div>
          <div>
            <div class="font-bold leading-tight">墨连 MoLian</div>
            <div class="text-[11px] text-slate-500">{{ isPublic ? '公共纯 P2P 运维' : '自建服务端运维' }}</div>
          </div>
        </button>
        <nav class="space-y-1 text-sm">
          <button @click="tab = 'dashboard'" :class="tab === 'dashboard' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <LayoutDashboard class="h-4 w-4" /> 概览仪表盘
          </button>
          <button @click="tab = 'rooms'" :class="tab === 'rooms' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Radio class="h-4 w-4" /> 活跃房间监控
          </button>
          <button @click="tab = 'devices'" :class="tab === 'devices' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Laptop class="h-4 w-4" /> 设备与审批
            <span v-if="stats.pending_devices" class="ml-auto rounded-full bg-amber-100 px-2 py-0.5 text-[11px] text-amber-700 dark:bg-amber-950 dark:text-amber-300">{{ stats.pending_devices }}</span>
          </button>
          <button @click="tab = 'users'" :class="tab === 'users' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Users class="h-4 w-4" /> 用户管理
          </button>
          <button @click="tab = 'settings'" :class="tab === 'settings' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Settings class="h-4 w-4" /> 系统与 SMTP
          </button>
          <button @click="tab = 'audit'" :class="tab === 'audit' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <ShieldCheck class="h-4 w-4" /> 审计日志
          </button>
        </nav>

        <div class="mt-8 border-t border-slate-200 pt-4 text-xs dark:border-slate-800">
          <div class="mb-2 px-2 font-medium text-slate-700 dark:text-slate-300">{{ user?.username }} (admin)</div>
          <button @click="view = 'landing'" class="mb-1 flex w-full items-center gap-2 rounded-xl px-2 py-2 text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-800">返回官网首页</button>
          <button @click="logout" class="flex w-full items-center gap-2 rounded-xl px-2 py-2 text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-800">
            <LogOut class="h-4 w-4" /> 退出登录
          </button>
        </div>
      </aside>

      <main class="flex-1 p-6">
        <div class="mb-6 flex items-center justify-between">
          <h2 class="text-xl font-bold">
            {{
              tab === 'dashboard' ? '概览仪表盘' :
              tab === 'rooms' ? '活跃房间监控（只读 / 可删除违规房间）' :
              tab === 'devices' ? '设备审批与固定虚拟 IP' :
              tab === 'users' ? '用户管理' :
              tab === 'settings' ? '系统与 SMTP 设置' : '审计日志'
            }}
          </h2>
          <button @click="loadAll" class="flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium hover:bg-slate-50 dark:border-slate-800 dark:bg-slate-900">
            <RefreshCw class="h-3.5 w-3.5" /> 刷新数据
          </button>
        </div>

        <!-- Dashboard -->
        <div v-if="tab === 'dashboard'" class="space-y-6">
          <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
            <div class="rounded-2xl border border-slate-200 bg-white p-5 dark:border-slate-800 dark:bg-slate-900">
              <div class="text-xs text-slate-500">在线节点</div>
              <div class="mt-2 text-3xl font-bold text-indigo-600">{{ stats.online_devices }}</div>
              <div class="mt-1 text-xs text-slate-400">总注册 {{ stats.total_devices }} 台</div>
            </div>
            <div class="rounded-2xl border border-slate-200 bg-white p-5 dark:border-slate-800 dark:bg-slate-900">
              <div class="text-xs text-slate-500">待审批设备</div>
              <div class="mt-2 text-3xl font-bold text-amber-500">{{ stats.pending_devices }}</div>
              <div class="mt-1 text-xs text-slate-400">活跃房间 {{ stats.total_networks }} 个</div>
            </div>
            <div class="rounded-2xl border border-slate-200 bg-white p-5 dark:border-slate-800 dark:bg-slate-900">
              <div class="text-xs text-slate-500">辅助中转状态</div>
              <div class="mt-2 text-lg font-bold" :class="stats.relay_allowed ? 'text-indigo-600' : 'text-emerald-600'">
                {{ stats.relay_allowed ? '已开启辅助中转' : '纯 P2P（禁用中转）' }}
              </div>
              <div class="mt-1 text-xs text-slate-400">累计中转 {{ formatBytes(stats.relay_bytes_total) }}</div>
            </div>
            <div class="rounded-2xl border border-slate-200 bg-white p-5 dark:border-slate-800 dark:bg-slate-900">
              <div class="text-xs text-slate-500">注册用户数</div>
              <div class="mt-2 text-3xl font-bold">{{ stats.total_users }}</div>
              <div class="mt-1 text-xs text-slate-400">模式：{{ stats.server_mode }}</div>
            </div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-5 dark:border-slate-800 dark:bg-slate-900">
            <h3 class="mb-3 text-sm font-semibold">在线节点 NAT 类型分布</h3>
            <div v-if="Object.keys(stats.nat_distribution || {}).length === 0" class="text-sm text-slate-400">暂无在线节点</div>
            <div v-else class="flex flex-wrap gap-3">
              <div v-for="(cnt, k) in stats.nat_distribution" :key="k" class="rounded-xl px-3 py-2 text-xs font-medium" :class="natInfo(k).cls">
                {{ natInfo(k).grade }} · {{ natInfo(k).label }}: <span class="font-bold">{{ cnt }}</span>
              </div>
            </div>
          </div>
        </div>

        <!-- Active Rooms Monitor (Per-room Relay Toggle + Delete) -->
        <div v-if="tab === 'rooms'" class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <div class="border-b border-slate-200 bg-slate-50/60 px-4 py-2.5 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950/60">
            新房间默认中转策略由启动参数 <code class="font-mono font-semibold">--mode {{ pubInfo.server_mode }}</code> 决定（public 默认关 / self_hosted 默认开）；管理员可在此为单个房间单独开关辅助中转。
          </div>
          <table class="w-full text-left text-sm">
            <thead class="border-b border-slate-200 bg-slate-50 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950">
              <tr><th class="px-4 py-3">房间名称</th><th class="px-4 py-3">8 位房间号</th><th class="px-4 py-3">模式</th><th class="px-4 py-3">房主状态</th><th class="px-4 py-3">多子网申报</th><th class="px-4 py-3">辅助中转</th><th class="px-4 py-3">操作</th></tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="r in rooms" :key="r.id">
                <td class="px-4 py-3 font-medium">{{ r.name }}</td>
                <td class="px-4 py-3 font-mono font-bold text-indigo-600">{{ r.room_code || '-' }}</td>
                <td class="px-4 py-3 text-xs">{{ r.room_mode === 'subnet' ? '虚拟子网' : '端口映射' }}</td>
                <td class="px-4 py-3 text-xs">
                  <span class="rounded-full px-2 py-0.5 font-medium" :class="r.host_online ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950' : 'bg-slate-100 text-slate-500 dark:bg-slate-800'">
                    {{ r.host_online ? '房主在线' : '房主离线' }}
                  </span>
                </td>
                <td class="px-4 py-3">
                  <button
                    @click="toggleRoomMultiSubnet(r)"
                    class="rounded-full px-2.5 py-1 text-xs font-medium transition"
                    :class="r.allow_multi_subnet ? 'bg-emerald-600 text-white hover:bg-emerald-700' : 'bg-slate-100 text-slate-500 hover:bg-slate-200 dark:bg-slate-800 dark:text-slate-400'"
                  >
                    {{ r.allow_multi_subnet ? '已允许' : '已关闭' }}
                  </button>
                </td>
                <td class="px-4 py-3">
                  <button
                    @click="toggleRoomRelay(r)"
                    class="rounded-full px-3 py-1 text-xs font-medium transition"
                    :class="r.allow_relay ? 'bg-indigo-600 text-white hover:bg-indigo-700' : 'bg-slate-100 text-slate-500 hover:bg-slate-200 dark:bg-slate-800 dark:text-slate-400'"
                  >
                    {{ r.allow_relay ? '已开启中转' : '纯 P2P（点击开启）' }}
                  </button>
                </td>
                <td class="px-4 py-3">
                  <button @click="deleteRoom(r)" class="flex items-center gap-1 rounded-lg bg-rose-50 px-2.5 py-1 text-xs text-rose-700 hover:bg-rose-100 dark:bg-rose-950 dark:text-rose-300">
                    <Trash2 class="h-3.5 w-3.5" /> 删除房间
                  </button>
                </td>
              </tr>
              <tr v-if="!rooms.length"><td colspan="6" class="px-4 py-8 text-center text-sm text-slate-400">暂无客户端创建的房间</td></tr>
            </tbody>
          </table>
        </div>

        <!-- Devices (Grouped by machine_id with search & ban/multi-connect controls) -->
        <div v-if="tab === 'devices'" class="space-y-4">
          <div class="flex flex-wrap items-center gap-3 rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <input
              v-model="deviceSearch"
              placeholder="搜索机器码 / 机器名 / 虚拟IP / 公网IP / 端口..."
              class="min-w-[240px] flex-1 rounded-xl border border-slate-300 bg-transparent px-3.5 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700"
            />
            <select v-model="deviceFilter" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700">
              <option value="all">全部状态</option>
              <option value="online">仅在线</option>
              <option value="pending">待审批</option>
              <option value="machine_banned">已封禁机器码</option>
              <option value="ip_banned">已封禁 IP</option>
              <option value="multi_blocked">已禁多开</option>
            </select>
            <div class="text-xs text-slate-500">共 {{ groupedDevices.length }} 台机器</div>
          </div>

          <div class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
            <table class="w-full text-left text-sm">
              <thead class="border-b border-slate-200 bg-slate-50 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950">
                <tr>
                  <th class="px-4 py-3">机器 / 机器码</th>
                  <th class="px-4 py-3">平台 / 端口</th>
                  <th class="px-4 py-3">虚拟 IP / 公网 IP</th>
                  <th class="px-4 py-3">NAT 评级</th>
                  <th class="px-4 py-3">策略 / 封禁</th>
                  <th class="px-4 py-3">管控操作</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
                <template v-for="g in groupedDevices" :key="g.key">
                  <tr class="hover:bg-slate-50/60 dark:hover:bg-slate-950/40">
                    <td class="px-4 py-3">
                      <div class="flex items-center gap-2 font-medium">
                        <span class="inline-block h-2 w-2 rounded-full" :class="g.online ? 'bg-emerald-500' : 'bg-slate-300'"></span>
                        <span>{{ g.name }}</span>
                        <span v-if="g.items.length > 1" class="rounded-full bg-indigo-50 px-2 py-0.5 text-[10px] font-medium text-indigo-600 dark:bg-indigo-950">
                          {{ g.items.length }} 条记录
                        </span>
                      </div>
                      <div class="mt-0.5 font-mono text-[11px] text-slate-400">
                        {{ g.machine_id ? `机器码: ${g.machine_id}` : '旧版客户端（未上报机器码）' }}
                      </div>
                    </td>
                    <td class="px-4 py-3 text-xs text-slate-500">
                      <div>{{ g.os }}/{{ g.arch }}</div>
                      <div class="mt-0.5 font-mono text-[11px] text-indigo-600">
                        {{ g.ui_ports_list.length ? `UI端口: ${g.ui_ports_list.join(', ')}` : 'UI端口: -' }}
                      </div>
                    </td>
                    <td class="px-4 py-3 font-mono text-xs">
                      <div>{{ g.virtual_ips.join(', ') || '-' }}</div>
                      <div class="mt-0.5 text-[11px] text-slate-400">{{ g.last_public_ip ? `公网: ${g.last_public_ip}` : '公网: -' }}</div>
                    </td>
                    <td class="px-4 py-3 text-xs">
                      <span class="rounded-full px-2 py-0.5 text-[11px] font-medium" :class="natInfo(g.last_nat_type).cls">
                        {{ natInfo(g.last_nat_type).grade }} · {{ natInfo(g.last_nat_type).label }}
                      </span>
                    </td>
                    <td class="px-4 py-3 text-[11px]">
                      <div class="flex flex-wrap gap-1">
                        <span v-if="g.machine_banned" class="rounded-full bg-rose-100 px-2 py-0.5 font-medium text-rose-700">机器已封禁</span>
                        <span v-if="g.ip_banned" class="rounded-full bg-rose-100 px-2 py-0.5 font-medium text-rose-700">IP已封禁</span>
                        <span v-if="g.block_multi_connect" class="rounded-full bg-amber-100 px-2 py-0.5 font-medium text-amber-700">已禁多开</span>
                        <span v-if="!g.machine_banned && !g.ip_banned && !g.block_multi_connect" class="rounded-full bg-emerald-50 px-2 py-0.5 text-emerald-700">正常</span>
                      </div>
                    </td>
                    <td class="px-4 py-3">
                      <div class="flex flex-wrap items-center gap-1.5 text-xs">
                        <button @click="toggleBanMachine(g)" :class="g.machine_banned ? 'bg-emerald-50 text-emerald-700' : 'bg-rose-50 text-rose-700'" class="rounded-lg px-2 py-1 hover:opacity-80">
                          {{ g.machine_banned ? '解封机器' : '封禁机器' }}
                        </button>
                        <button @click="toggleMultiConnect(g)" :class="g.block_multi_connect ? 'bg-indigo-600 text-white' : 'bg-amber-50 text-amber-700'" class="rounded-lg px-2 py-1 hover:opacity-80">
                          {{ g.block_multi_connect ? '允许N开' : '禁多开' }}
                        </button>
                        <button v-if="g.last_public_ip" @click="toggleBanIp(g)" :class="g.ip_banned ? 'bg-emerald-50 text-emerald-700' : 'bg-rose-50 text-rose-700'" class="rounded-lg px-2 py-1 hover:opacity-80">
                          {{ g.ip_banned ? '解封IP' : '封禁IP' }}
                        </button>
                        <button @click="toggleExpandMachine(g.key)" class="rounded-lg border border-slate-200 px-2 py-1 text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:text-slate-300">
                          {{ expandedMachines[g.key] ? '收起' : `明细(${g.items.length})` }}
                        </button>
                      </div>
                    </td>
                  </tr>
                  <tr v-if="expandedMachines[g.key]" v-for="d in g.items" :key="d.id" class="bg-slate-50/70 text-xs dark:bg-slate-950/60">
                    <td class="px-8 py-2 font-mono text-slate-500">
                      <span class="mr-1.5 inline-block h-1.5 w-1.5 rounded-full" :class="d.online ? 'bg-emerald-500' : 'bg-slate-300'"></span>
                      ID: {{ d.id.slice(0, 8) }} · {{ d.name }}
                    </td>
                    <td class="px-4 py-2 font-mono text-slate-500">端口: {{ d.ui_port || '-' }}</td>
                    <td class="px-4 py-2 font-mono">{{ d.virtual_ip }}<span v-if="d.is_fixed_ip" class="ml-1 rounded bg-indigo-50 px-1 text-[10px] text-indigo-600">固定</span></td>
                    <td class="px-4 py-2 text-slate-500">{{ d.approval_status }}</td>
                    <td class="px-4 py-2 text-slate-400">{{ d.last_seen_at ? d.last_seen_at.slice(0, 19).replace('T', ' ') : '-' }}</td>
                    <td class="px-4 py-2">
                      <div class="flex items-center gap-1.5">
                        <button @click="approve(d.id, 'approved')" class="rounded bg-emerald-50 px-2 py-0.5 text-emerald-700">通过</button>
                        <button @click="approve(d.id, 'rejected')" class="rounded bg-amber-50 px-2 py-0.5 text-amber-700">拒绝</button>
                        <button @click="approve(d.id, 'blocked')" class="rounded bg-rose-50 px-2 py-0.5 text-rose-700">封禁</button>
                        <button @click="bindIp(d)" class="rounded border border-slate-200 px-2 py-0.5 dark:border-slate-700">固定IP</button>
                      </div>
                    </td>
                  </tr>
                </template>
                <tr v-if="!groupedDevices.length"><td colspan="6" class="px-4 py-8 text-center text-sm text-slate-400">暂无匹配设备</td></tr>
              </tbody>
            </table>
          </div>
        </div>

        <!-- Users -->
        <div v-if="tab === 'users'" class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <table class="w-full text-left text-sm">
            <thead class="border-b border-slate-200 bg-slate-50 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950">
              <tr><th class="px-4 py-3">用户名</th><th class="px-4 py-3">邮箱</th><th class="px-4 py-3">角色</th><th class="px-4 py-3">状态</th></tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="u in users" :key="u.id">
                <td class="px-4 py-3 font-medium">{{ u.username }}</td>
                <td class="px-4 py-3 text-xs text-slate-500">{{ u.email }}</td>
                <td class="px-4 py-3 text-xs">{{ u.role }}</td>
                <td class="px-4 py-3 text-xs">{{ u.status }}</td>
              </tr>
            </tbody>
          </table>
        </div>

        <!-- Settings -->
        <div v-if="tab === 'settings'" class="max-w-3xl space-y-5">
          <div class="rounded-2xl border border-slate-200 bg-white p-6 space-y-4 dark:border-slate-800 dark:bg-slate-900">
            <h3 class="font-semibold">注册策略与默认参数</h3>
            <div class="rounded-xl bg-slate-50 px-3.5 py-2.5 text-xs text-slate-500 dark:bg-slate-800/60 dark:text-slate-400">
              「打洞失败辅助中转」已移至 <strong>「活跃房间监控」</strong> 按房间独立开关（新房间默认状态由启动参数 <code class="font-mono font-semibold">--mode {{ pubInfo.server_mode }}</code> 决定：<code>public</code> 默认关 / <code>self_hosted</code> 默认开）。
            </div>
            <label class="flex items-center justify-between text-sm"><span>允许开放注册</span><input type="checkbox" v-model="settings.allow_register" class="h-4 w-4 accent-indigo-600" /></label>
            <label class="flex items-center justify-between text-sm">
              <div>
                <div>新建房间默认允许多子网申报</div>
                <div class="text-xs text-slate-500">默认关闭；管理员也可在「活跃房间监控」按房间单独开启</div>
              </div>
              <input type="checkbox" v-model="settings.default_allow_multi_subnet" class="h-4 w-4 accent-indigo-600" />
            </label>
            <label class="flex items-center justify-between text-sm"><span>注册强制验证邮箱验证码</span><input type="checkbox" v-model="settings.require_email_verify" class="h-4 w-4 accent-indigo-600" /></label>
            <div class="grid gap-3 sm:grid-cols-2">
              <div>
                <label class="mb-1 block text-xs text-slate-500">默认网络 CIDR</label>
                <input v-model="settings.default_network_cidr" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
              </div>
              <div>
                <label class="mb-1 block text-xs text-slate-500">中转限速 (KB/s，0 为不限)</label>
                <input v-model.number="settings.relay_rate_limit_kbps" type="number" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              </div>
            </div>
          </div>

          <div class="rounded-2xl border border-slate-200 bg-white p-6 space-y-4 dark:border-slate-800 dark:bg-slate-900">
            <h3 class="flex items-center gap-2 font-semibold"><Mail class="h-4 w-4" /> SMTP 邮箱验证码服务</h3>
            <div class="grid gap-3 sm:grid-cols-2">
              <input v-model="settings.smtp_host" placeholder="SMTP 主机 (如 smtp.qq.com)" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              <input v-model.number="settings.smtp_port" type="number" placeholder="端口 (465/587)" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              <input v-model="settings.smtp_username" placeholder="SMTP 用户名" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              <input v-model="settings.smtp_password" type="password" placeholder="SMTP 授权码/密码" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              <input v-model="settings.smtp_from" placeholder="发件人邮箱" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700 sm:col-span-2" />
            </div>
            <div class="flex flex-wrap items-center gap-3">
              <button @click="saveSettings" class="rounded-xl bg-indigo-600 px-5 py-2 text-sm font-medium text-white hover:bg-indigo-700">保存全部设置</button>
              <input v-model="testEmail" placeholder="测试收件邮箱" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              <button @click="sendTestSmtp" class="rounded-xl border border-slate-300 px-4 py-2 text-sm hover:bg-slate-50 dark:border-slate-700">发送测试邮件</button>
            </div>
          </div>
        </div>

        <!-- Audit Logs -->
        <div v-if="tab === 'audit'" class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <table class="w-full text-left text-xs">
            <thead class="border-b border-slate-200 bg-slate-50 text-slate-500 dark:border-slate-800 dark:bg-slate-950">
              <tr><th class="px-4 py-3">时间</th><th class="px-4 py-3">动作</th><th class="px-4 py-3">目标</th><th class="px-4 py-3">操作者</th></tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="l in logs" :key="l.id">
                <td class="px-4 py-2.5 font-mono text-slate-500">{{ l.created_at }}</td>
                <td class="px-4 py-2.5 font-medium">{{ l.action }}</td>
                <td class="px-4 py-2.5 font-mono">{{ l.target }}</td>
                <td class="px-4 py-2.5 text-slate-500">{{ l.actor_id || 'system' }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </main>
    </div>
  </div>
</template>
