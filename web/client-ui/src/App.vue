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
} from 'lucide-vue-next'

const authed = ref(false)
const uiMeta = ref({ has_saved_account: false, server_url: 'https://natrce.moyefu.cn', os: '', arch: '' })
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
  room_pin: '',
})
const joinForm = ref({
  room_code: '',
  room_pin: '',
})

const status = ref({
  os: '',
  arch: '',
  role: 'none', // none | host | member
  room_code: '',
  room_has_pin: false,
  user: null,
  connected: false,
  status_text: '未接入房间',
  server_mode: '',
  virtual_ip: '',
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
const newRoute = ref('')
const newFwd = ref({ name: '', protocol: 'tcp', local_port: 8080, remote_vip: '10.144.0.3', remote_port: 80, enabled: true })
let timer = null

function notify(msg) {
  toast.value = msg
  setTimeout(() => {
    if (toast.value === msg) toast.value = ''
  }, 3500)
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
    authed.value = !!meta.authenticated
    if (authed.value) {
      await refresh()
    }
  } catch (e) {
    // ignore
  }
}

async function refresh() {
  if (!authed.value) return
  try {
    const [st, l] = await Promise.all([api('/api/status'), api('/api/logs')])
    status.value = st
    logs.value = l.logs || []
  } catch (e) {
    // handled in api()
  }
}

async function doLogin() {
  if (!loginForm.value.account.trim() || !loginForm.value.password) {
    return notify('请输入账号和密码')
  }
  loading.value = true
  try {
    await api('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify(loginForm.value),
    })
    loginForm.value.password = ''
    authed.value = true
    notify('登录成功，请选择创建服务或加入房间')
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
  if (createForm.value.room_pin && !/^\d{4}$/.test(createForm.value.room_pin.trim())) {
    return notify('房间密码必须是 4 位纯数字（或留空）')
  }
  loading.value = true
  try {
    const res = await api('/api/rooms/create', {
      method: 'POST',
      body: JSON.stringify(createForm.value),
    })
    notify(`服务已创建！房间号：${res.room_code}`)
    tab.value = 'overview'
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loading.value = false
  }
}

async function doJoinByCode() {
  if (!/^\d{6}$/.test(joinForm.value.room_code.trim())) {
    return notify('请输入 6 位纯数字房间号')
  }
  loading.value = true
  try {
    const res = await api('/api/rooms/join', {
      method: 'POST',
      body: JSON.stringify(joinForm.value),
    })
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
    const res = await api('/api/rooms/join', {
      method: 'POST',
      body: JSON.stringify({ network_id: netId }),
    })
    notify(`已接入同账号房间 ${res.room_code}（虚拟 IP: ${res.virtual_ip}）`)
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
  const val = window.prompt('请输入新的 4 位纯数字密码（留空表示取消密码）', '')
  if (val === null) return
  if (val.trim() !== '' && !/^\d{4}$/.test(val.trim())) {
    return notify('密码必须是 4 位纯数字')
  }
  try {
    const res = await api('/api/rooms/pin', {
      method: 'PATCH',
      body: JSON.stringify({ room_pin: val.trim() }),
    })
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

async function saveConfig() {
  try {
    await api('/api/config', {
      method: 'PUT',
      body: JSON.stringify(status.value.config),
    })
    notify('配置已保存并持久化')
  } catch (e) {
    notify(e.message)
  }
}

function addRoute() {
  const v = newRoute.value.trim()
  if (!v) return
  if (!status.value.config.subnet_routes.includes(v)) {
    status.value.config.subnet_routes.push(v)
  }
  newRoute.value = ''
}

function removeRoute(idx) {
  status.value.config.subnet_routes.splice(idx, 1)
}

function addForward() {
  if (!newFwd.value.name.trim()) return notify('请填写规则名称')
  status.value.config.port_forwards.push({ ...newFwd.value })
  newFwd.value = { name: '', protocol: 'tcp', local_port: 8080, remote_vip: '10.144.0.3', remote_port: 80, enabled: true }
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

onMounted(() => {
  bootstrap()
  timer = setInterval(() => {
    if (authed.value) refresh()
  }, 3000)
})

onUnmounted(() => {
  if (timer) clearInterval(timer)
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

    <!-- VIEW 1: Login / Unlock -->
    <div v-if="!authed" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <h1 class="text-xl font-bold">墨连 MoLian</h1>
            <p class="text-xs text-slate-500">
              {{ uiMeta.has_saved_account ? '控制台已锁定，请输入绑定账号密码解锁' : '登录账号后选择创建服务或通过房间号加入' }}
            </p>
          </div>
        </div>

        <form @submit.prevent="doLogin" class="space-y-4">
          <div>
            <label class="mb-1 block text-xs font-medium text-slate-500">邮箱或用户名</label>
            <input
              v-model="loginForm.account"
              placeholder="请输入服务端注册的邮箱或用户名"
              class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700"
              required
            />
          </div>
          <div>
            <label class="mb-1 block text-xs font-medium text-slate-500">密码</label>
            <input
              v-model="loginForm.password"
              type="password"
              placeholder="请输入密码"
              class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-sm outline-none focus:border-indigo-500 dark:border-slate-700"
              required
            />
          </div>

          <div class="rounded-xl border border-slate-200 dark:border-slate-800">
            <button
              type="button"
              @click="showServerOpt = !showServerOpt"
              class="flex w-full items-center justify-between px-3.5 py-2.5 text-xs font-medium text-slate-500"
            >
              <span>服务器设置（{{ loginForm.server_url }}）</span>
              <ChevronDown class="h-4 w-4 transition" :class="showServerOpt ? 'rotate-180' : ''" />
            </button>
            <div v-if="showServerOpt" class="space-y-2.5 border-t border-slate-200 p-3.5 dark:border-slate-800">
              <input v-model="loginForm.server_url" placeholder="信令地址 (https://natrce.moyefu.cn)" class="w-full rounded-lg border border-slate-300 bg-transparent px-3 py-1.5 font-mono text-xs dark:border-slate-700" />
              <input v-model="loginForm.stun_addr" placeholder="STUN 地址（留空自动获取）" class="w-full rounded-lg border border-slate-300 bg-transparent px-3 py-1.5 font-mono text-xs dark:border-slate-700" />
            </div>
          </div>

          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-semibold text-white transition hover:bg-indigo-700 disabled:opacity-60">
            {{ loading ? '验证中...' : (uiMeta.has_saved_account ? '解锁控制台' : '登录进入大厅') }}
          </button>
        </form>

        <div class="mt-5 flex items-center justify-between text-xs text-slate-500">
          <span>{{ uiMeta.os }}/{{ uiMeta.arch }}</span>
          <a :href="loginForm.server_url" target="_blank" rel="noopener" class="flex items-center gap-1 font-medium text-indigo-600 hover:underline dark:text-indigo-400">
            去服务端注册 <ExternalLink class="h-3.5 w-3.5" />
          </a>
        </div>
      </div>
    </div>

    <!-- VIEW 2: Lobby (Create Host or Join Room) -->
    <div v-else-if="status.role === 'none'" class="mx-auto max-w-4xl px-4 py-8">
      <header class="mb-6 flex items-center justify-between rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-600 font-bold text-white">墨</div>
          <div>
            <h1 class="text-lg font-bold">墨连 MoLian · 组网大厅</h1>
            <p class="text-xs text-slate-500">当前账号：{{ status.user?.username }} · 请选择创建服务或加入房间</p>
          </div>
        </div>
        <div class="flex items-center gap-2">
          <button @click="refresh" class="rounded-xl border border-slate-200 p-2 text-slate-500 hover:bg-slate-50 dark:border-slate-700" title="刷新房间列表">
            <RefreshCw class="h-4 w-4" />
          </button>
          <button @click="doLogout" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-3 py-2 text-xs font-medium text-slate-600 hover:bg-rose-50 hover:text-rose-600 dark:border-slate-700 dark:text-slate-300">
            <LogOut class="h-3.5 w-3.5" /> 退出登录
          </button>
        </div>
      </header>

      <div class="grid gap-5 md:grid-cols-2">
        <!-- Create Host Service -->
        <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
          <div class="mb-4 flex items-center gap-2.5">
            <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600 dark:bg-indigo-950 dark:text-indigo-300">
              <Server class="h-5 w-5" />
            </div>
            <div>
              <h2 class="font-bold">创建服务（成为房主）</h2>
              <p class="text-xs text-slate-500">生成固定 6 位数字房间号，可配置子网申报与端口映射</p>
            </div>
          </div>
          <form @submit.prevent="doCreateRoom" class="space-y-3">
            <input v-model="createForm.name" placeholder="房间/服务名称" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" required />
            <div class="grid grid-cols-2 gap-2.5">
              <input v-model="createForm.cidr" placeholder="子网 10.144.0.0/24" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-xs dark:border-slate-700" />
              <input v-model="createForm.room_pin" maxlength="4" placeholder="可选 4 位数字密码" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-xs dark:border-slate-700" />
            </div>
            <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-semibold text-white transition hover:bg-indigo-700">
              创建服务并启动
            </button>
          </form>
        </div>

        <!-- Join by 6-digit Room Code -->
        <div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm dark:border-slate-800 dark:bg-slate-900">
          <div class="mb-4 flex items-center gap-2.5">
            <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-emerald-50 text-emerald-600 dark:bg-emerald-950 dark:text-emerald-300">
              <LogIn class="h-5 w-5" />
            </div>
            <div>
              <h2 class="font-bold">通过房间号加入</h2>
              <p class="text-xs text-slate-500">输入房主提供的 6 位纯数字房间号（及可选 4 位密码）</p>
            </div>
          </div>
          <form @submit.prevent="doJoinByCode" class="space-y-3">
            <input v-model="joinForm.room_code" maxlength="6" placeholder="6 位纯数字房间号" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2.5 text-center font-mono text-lg tracking-[0.25em] outline-none focus:border-emerald-500 dark:border-slate-700" required />
            <input v-model="joinForm.room_pin" maxlength="4" placeholder="4 位数字密码（无密码留空）" class="w-full rounded-xl border border-slate-300 bg-transparent px-3.5 py-2 text-center font-mono text-sm dark:border-slate-700" />
            <button :disabled="loading" class="w-full rounded-xl bg-emerald-600 py-2.5 text-sm font-semibold text-white transition hover:bg-emerald-700">
              加入组网
            </button>
          </form>
        </div>
      </div>

      <!-- Same-account Auto-discovered Rooms -->
      <div class="mt-6 rounded-2xl border border-slate-200 bg-white p-5 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <h3 class="mb-3 text-sm font-semibold">同账号已创建的房间（自动发现）</h3>
        <div v-if="!status.networks?.length" class="py-6 text-center text-xs text-slate-400">
          当前账号尚未创建任何房间，可以在上方点击「创建服务」开始组网。
        </div>
        <div v-else class="grid gap-3 sm:grid-cols-2">
          <div v-for="n in status.networks" :key="n.id" class="flex items-center justify-between rounded-xl border border-slate-200 p-3.5 dark:border-slate-800">
            <div>
              <div class="font-medium">{{ n.name }}</div>
              <div class="mt-0.5 flex items-center gap-2 font-mono text-xs text-slate-500">
                <span>房间号 {{ n.room_code || '-' }}</span>
                <span>· {{ n.cidr }}</span>
                <span v-if="n.has_pin" class="rounded bg-amber-50 px-1.5 py-0.5 text-[10px] text-amber-600 dark:bg-amber-950">有密码</span>
              </div>
            </div>
            <button @click="doJoinExisting(n.id)" :disabled="loading" class="rounded-lg bg-indigo-50 px-3 py-1.5 text-xs font-medium text-indigo-600 hover:bg-indigo-100 dark:bg-indigo-950 dark:text-indigo-300">
              接入
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- VIEW 3: Member Minimal Read-Only View -->
    <div v-else-if="status.role === 'member'" class="mx-auto max-w-3xl px-4 py-8">
      <header class="mb-6 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-emerald-600 text-lg font-bold text-white">墨</div>
          <div>
            <div class="flex items-center gap-2">
              <h1 class="text-lg font-bold">已加入组网</h1>
              <span class="rounded-full bg-emerald-50 px-2.5 py-0.5 font-mono text-xs font-semibold text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300">
                房间号 {{ status.room_code }}
              </span>
            </div>
            <div class="flex items-center gap-2 text-xs text-slate-500">
              <span class="inline-block h-2 w-2 rounded-full" :class="status.connected ? 'bg-emerald-500' : 'bg-slate-300'"></span>
              {{ status.status_text }}
              <span v-if="status.virtual_ip" class="font-mono text-indigo-600">· 本机虚拟 IP {{ status.virtual_ip }}</span>
            </div>
          </div>
        </div>
        <button @click="doLeaveRoom" class="flex items-center gap-1.5 rounded-xl bg-rose-600 px-4 py-2 text-sm font-medium text-white hover:bg-rose-700">
          <ArrowLeft class="h-4 w-4" /> 断开并返回大厅
        </button>
      </header>

      <div class="mb-5 grid gap-4 sm:grid-cols-3">
        <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
          <div class="text-xs text-slate-500">本机虚拟 IP</div>
          <div class="mt-1 font-mono text-lg font-bold text-indigo-600">{{ status.virtual_ip || '-' }}</div>
        </div>
        <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
          <div class="text-xs text-slate-500">NAT 类型</div>
          <div class="mt-1 text-lg font-bold">{{ status.nat_type }}</div>
        </div>
        <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
          <div class="text-xs text-slate-500">安全加密</div>
          <div class="mt-1 flex items-center gap-1 text-sm font-bold text-emerald-600">
            <Shield class="h-4 w-4" /> E2EE 已启用
          </div>
        </div>
      </div>

      <div class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
        <div class="border-b border-slate-200 px-5 py-3 text-xs font-semibold text-slate-500 dark:border-slate-800">
          组网节点（只读模式，子网申报与端口映射仅房主可操作）
        </div>
        <table class="w-full text-left text-sm">
          <thead class="bg-slate-50 text-xs text-slate-500 dark:bg-slate-950">
            <tr><th class="px-4 py-2.5">设备</th><th class="px-4 py-2.5">虚拟 IP</th><th class="px-4 py-2.5">通道</th><th class="px-4 py-2.5">延迟</th></tr>
          </thead>
          <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
            <tr v-for="p in status.peers" :key="p.device_id">
              <td class="px-4 py-3 font-medium">{{ p.name }}</td>
              <td class="px-4 py-3 font-mono text-xs">{{ p.virtual_ip }}</td>
              <td class="px-4 py-3">
                <span class="rounded-full px-2.5 py-0.5 text-xs font-medium" :class="transportLabel(p.transport).cls">{{ transportLabel(p.transport).text }}</span>
              </td>
              <td class="px-4 py-3 font-mono text-xs">{{ p.rtt_ms != null ? `${p.rtt_ms} ms` : '-' }}</td>
            </tr>
            <tr v-if="!status.peers.length">
              <td colspan="4" class="px-4 py-8 text-center text-xs text-slate-400">正在等待房主与其他节点上线...</td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <!-- VIEW 4: Host Full Console -->
    <div v-else class="mx-auto max-w-5xl px-4 py-6">
      <header class="mb-6 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="text-lg font-bold">墨连 MoLian</h1>
              <span class="rounded-full bg-indigo-50 px-2.5 py-0.5 text-[11px] font-semibold text-indigo-600 dark:bg-indigo-950 dark:text-indigo-300">房主模式</span>
              <button @click="copyRoomCode" class="flex items-center gap-1 rounded-full border border-indigo-200 bg-indigo-50/70 px-2.5 py-0.5 font-mono text-xs font-bold text-indigo-700 hover:bg-indigo-100 dark:border-indigo-800 dark:bg-indigo-950 dark:text-indigo-200">
                房间号 {{ status.room_code }} <Copy class="h-3 w-3" />
              </button>
              <button @click="changePin" class="flex items-center gap-1 rounded-full border border-slate-200 px-2 py-0.5 text-[11px] text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:text-slate-300">
                <KeyRound class="h-3 w-3" /> {{ status.room_has_pin ? '修改密码' : '设 4 位密码' }}
              </button>
            </div>
            <div class="flex items-center gap-2 text-xs text-slate-500">
              <span class="inline-block h-2 w-2 rounded-full" :class="status.connected ? 'bg-emerald-500' : 'bg-slate-300'"></span>
              {{ status.status_text }}
              <span v-if="status.virtual_ip" class="font-mono text-indigo-600">· {{ status.virtual_ip }}</span>
            </div>
          </div>
        </div>

        <div class="flex items-center gap-2">
          <button @click="refresh" class="rounded-xl border border-slate-200 p-2.5 text-slate-500 hover:bg-slate-50 dark:border-slate-700" title="刷新"><RefreshCw class="h-4 w-4" /></button>
          <button @click="doLeaveRoom" class="flex items-center gap-1.5 rounded-xl bg-rose-600 px-4 py-2 text-sm font-medium text-white hover:bg-rose-700">
            <Power class="h-4 w-4" /> 关闭服务并返回大厅
          </button>
        </div>
      </header>

      <div class="mb-5 flex flex-wrap gap-2">
        <button @click="tab = 'overview'" :class="tab === 'overview' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><Globe class="h-4 w-4" /> 节点与状态</button>
        <button @click="tab = 'routes'" :class="tab === 'routes' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><Network class="h-4 w-4" /> 子网申报与映射</button>
        <button @click="tab = 'settings'" :class="tab === 'settings' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><SlidersHorizontal class="h-4 w-4" /> 高级设置</button>
        <button @click="tab = 'logs'" :class="tab === 'logs' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800"><Terminal class="h-4 w-4" /> 运行日志</button>
      </div>

      <div v-if="tab === 'overview'" class="space-y-5">
        <div class="grid gap-4 sm:grid-cols-3">
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">本机 NAT 类型</div>
            <div class="mt-1.5 text-lg font-bold">{{ status.nat_type }}</div>
            <div class="mt-1 truncate text-xs text-slate-400">STUN：{{ status.config.stun_addr || '自动发现' }}</div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">数据面加密</div>
            <div class="mt-1.5 flex items-center gap-1.5 text-sm font-bold text-emerald-600"><Shield class="h-4 w-4" /> X25519 + ChaCha20</div>
            <div class="mt-1 truncate font-mono text-[11px] text-slate-400">公钥: {{ status.public_key }}</div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">辅助中转</div>
            <div class="mt-1.5 text-lg font-bold" :class="status.relay_available ? 'text-indigo-600' : 'text-slate-500'">{{ status.relay_available ? '服务端已开启' : '纯 P2P 模式' }}</div>
            <div class="mt-1 text-xs text-slate-400">服务器：{{ status.config.server_url }}</div>
          </div>
        </div>

        <div class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <div class="border-b border-slate-200 px-5 py-3 text-sm font-semibold dark:border-slate-800">已接入成员节点</div>
          <table class="w-full text-left text-sm">
            <thead class="bg-slate-50 text-xs text-slate-500 dark:bg-slate-950">
              <tr><th class="px-4 py-2.5">设备</th><th class="px-4 py-2.5">虚拟 IP</th><th class="px-4 py-2.5">通道类型</th><th class="px-4 py-2.5">延迟</th><th class="px-4 py-2.5">速率</th></tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="p in status.peers" :key="p.device_id">
                <td class="px-4 py-3 font-medium">{{ p.name }}</td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.virtual_ip }}</td>
                <td class="px-4 py-3"><span class="rounded-full px-2.5 py-0.5 text-xs font-medium" :class="transportLabel(p.transport).cls">{{ transportLabel(p.transport).text }}</span></td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.rtt_ms != null ? `${p.rtt_ms} ms` : '-' }}</td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.tx_kbps.toFixed(1) }} / {{ p.rx_kbps.toFixed(1) }} KB/s</td>
              </tr>
              <tr v-if="!status.peers.length">
                <td colspan="5" class="px-4 py-8 text-center text-sm text-slate-400">把房间号 <strong>{{ status.room_code }}</strong> 发给其他客户端即可加入组网。</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>

      <div v-if="tab === 'routes'" class="space-y-5">
        <div class="rounded-2xl border border-slate-200 bg-white p-5 space-y-3 dark:border-slate-800 dark:bg-slate-900">
          <h3 class="font-semibold">子网路由申报（暴露摄像头 / NAS 所在局域网）</h3>
          <div class="flex gap-2">
            <input v-model="newRoute" placeholder="例如：192.168.1.0/24" class="flex-1 rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
            <button @click="addRoute" class="flex items-center gap-1 rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white"><Plus class="h-4 w-4" /> 添加</button>
          </div>
          <div class="flex flex-wrap gap-2">
            <div v-for="(r, idx) in status.config.subnet_routes" :key="r" class="flex items-center gap-2 rounded-xl bg-slate-100 px-3 py-1.5 font-mono text-xs dark:bg-slate-800">
              {{ r }} <button @click="removeRoute(idx)" class="text-rose-500"><Trash2 class="h-3.5 w-3.5" /></button>
            </div>
          </div>
        </div>

        <div class="rounded-2xl border border-slate-200 bg-white p-5 space-y-3 dark:border-slate-800 dark:bg-slate-900">
          <h3 class="font-semibold">无虚拟网卡兜底：本地端口映射</h3>
          <div class="grid gap-2 sm:grid-cols-5">
            <input v-model="newFwd.name" placeholder="名称 (如 NAS)" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
            <select v-model="newFwd.protocol" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700">
              <option value="tcp">TCP</option><option value="udp">UDP</option>
            </select>
            <input v-model.number="newFwd.local_port" type="number" placeholder="本地端口" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
            <input v-model="newFwd.remote_vip" placeholder="对端虚拟IP" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
            <div class="flex gap-2">
              <input v-model.number="newFwd.remote_port" type="number" placeholder="对端端口" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
              <button @click="addForward" class="rounded-xl bg-indigo-600 px-3 text-white"><Plus class="h-4 w-4" /></button>
            </div>
          </div>
          <div class="space-y-2 text-xs">
            <div v-for="(f, idx) in status.config.port_forwards" :key="idx" class="flex items-center justify-between rounded-xl bg-slate-50 px-3 py-2 dark:bg-slate-800">
              <span><strong>{{ f.name }}</strong> · {{ f.protocol.toUpperCase() }} localhost:{{ f.local_port }} → {{ f.remote_vip }}:{{ f.remote_port }}</span>
              <button @click="status.config.port_forwards.splice(idx, 1)" class="text-rose-500">移除</button>
            </div>
          </div>
          <button @click="saveConfig" class="rounded-xl bg-indigo-600 px-5 py-2 text-sm font-medium text-white hover:bg-indigo-700">保存子网与映射配置</button>
        </div>
      </div>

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

      <div v-if="tab === 'logs'" class="rounded-2xl border border-slate-200 bg-slate-950 p-4 font-mono text-xs text-emerald-400">
        <div v-if="!logs.length" class="text-slate-500">暂无日志输出...</div>
        <div v-for="(line, i) in logs" :key="i" class="leading-relaxed">{{ line }}</div>
      </div>
    </div>
  </div>
</template>
