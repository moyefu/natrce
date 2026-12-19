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
} from 'lucide-vue-next'

const tab = ref('overview')
const toast = ref('')
const loginLoading = ref(false)
const showServerOpt = ref(false)
const loginForm = ref({
  account: '',
  password: '',
  server_url: 'https://natrce.moyefu.cn',
  stun_addr: '',
})

const status = ref({
  os: '',
  arch: '',
  logged_in: false,
  user: null,
  connected: false,
  status_text: '未连接',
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
let syncedLoginDefaults = false

function notify(msg) {
  toast.value = msg
  setTimeout(() => {
    if (toast.value === msg) toast.value = ''
  }, 3500)
}

async function api(path, opts = {}) {
  const res = await fetch(path, {
    headers: { 'Content-Type': 'application/json' },
    ...opts,
  })
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new Error(data.error || `请求失败 (${res.status})`)
  return data
}

async function refresh() {
  try {
    const [st, l] = await Promise.all([api('/api/status'), api('/api/logs')])
    status.value = st
    logs.value = l.logs || []
    if (!syncedLoginDefaults && st.config?.server_url) {
      loginForm.value.server_url = st.config.server_url
      loginForm.value.stun_addr = st.config.stun_addr || ''
      syncedLoginDefaults = true
    }
  } catch (e) {
    // ignore background polling error
  }
}

async function doLogin() {
  if (!loginForm.value.account.trim() || !loginForm.value.password) {
    return notify('请输入账号和密码')
  }
  loginLoading.value = true
  try {
    const res = await api('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify(loginForm.value),
    })
    loginForm.value.password = ''
    if (res.approval_status === 'approved') {
      notify(`登录成功！已自动绑定并连接（虚拟 IP: ${res.virtual_ip}）`)
    } else {
      notify(`登录成功！设备当前状态：${res.approval_status}，请在服务端控制台审批`)
    }
    await refresh()
  } catch (e) {
    notify(e.message)
  } finally {
    loginLoading.value = false
  }
}

async function doLogout() {
  try {
    await api('/api/auth/logout', { method: 'POST' })
    notify('已退出登录')
    await refresh()
  } catch (e) {
    notify(e.message)
  }
}

async function switchNetwork(ev) {
  const netId = ev.target.value
  if (!netId) return
  try {
    const res = await api('/api/networks/select', {
      method: 'POST',
      body: JSON.stringify({ network_id: netId }),
    })
    notify(`已切换网络，虚拟 IP: ${res.virtual_ip}`)
    await refresh()
  } catch (e) {
    notify(e.message)
  }
}

async function toggleConnect() {
  try {
    if (status.value.connected) {
      await api('/api/disconnect', { method: 'POST' })
      notify('已断开连接')
    } else {
      await api('/api/connect', { method: 'POST' })
      notify('正在连接墨连网络...')
    }
    await refresh()
  } catch (e) {
    notify(e.message)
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
  refresh()
  timer = setInterval(refresh, 3000)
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

    <!-- Minimal One-Click Login View -->
    <div v-if="!status.logged_in" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <h1 class="text-xl font-bold">墨连 MoLian</h1>
            <p class="text-xs text-slate-500">登录账号，自动绑定本机并一键直连</p>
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
              class="flex w-full items-center justify-between px-3.5 py-2.5 text-xs font-medium text-slate-500 hover:text-slate-700 dark:hover:text-slate-300"
            >
              <span>服务器设置（默认：{{ loginForm.server_url }}）</span>
              <ChevronDown class="h-4 w-4 transition" :class="showServerOpt ? 'rotate-180' : ''" />
            </button>
            <div v-if="showServerOpt" class="space-y-2.5 border-t border-slate-200 p-3.5 dark:border-slate-800">
              <div>
                <label class="mb-1 block text-[11px] text-slate-400">信令服务器地址</label>
                <input
                  v-model="loginForm.server_url"
                  class="w-full rounded-lg border border-slate-300 bg-transparent px-3 py-1.5 font-mono text-xs outline-none focus:border-indigo-500 dark:border-slate-700"
                />
              </div>
              <div>
                <label class="mb-1 block text-[11px] text-slate-400">STUN 地址（留空自动从服务端获取）</label>
                <input
                  v-model="loginForm.stun_addr"
                  placeholder="例如：stun.moyefu.cn:23478"
                  class="w-full rounded-lg border border-slate-300 bg-transparent px-3 py-1.5 font-mono text-xs outline-none focus:border-indigo-500 dark:border-slate-700"
                />
              </div>
            </div>
          </div>

          <button
            :disabled="loginLoading"
            class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-semibold text-white transition hover:bg-indigo-700 disabled:opacity-60"
          >
            {{ loginLoading ? '正在登录并自动连接...' : '登录并一键连接' }}
          </button>
        </form>

        <div class="mt-5 flex items-center justify-between text-xs text-slate-500">
          <span>{{ status.os }}/{{ status.arch }}</span>
          <a
            :href="loginForm.server_url"
            target="_blank"
            rel="noopener"
            class="flex items-center gap-1 font-medium text-indigo-600 hover:underline dark:text-indigo-400"
          >
            还没有账号？去服务端注册 <ExternalLink class="h-3.5 w-3.5" />
          </a>
        </div>
      </div>
    </div>

    <!-- Main Logged-in Dashboard -->
    <div v-else class="mx-auto max-w-5xl px-4 py-6">
      <header class="mb-6 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="text-lg font-bold">墨连 MoLian</h1>
              <span class="rounded-full bg-slate-100 px-2 py-0.5 font-mono text-[11px] text-slate-500 dark:bg-slate-800">
                {{ status.os }}/{{ status.arch }}
              </span>
              <span v-if="status.user" class="rounded-full bg-indigo-50 px-2.5 py-0.5 text-[11px] font-medium text-indigo-600 dark:bg-indigo-950 dark:text-indigo-300">
                {{ status.user.username }}
              </span>
            </div>
            <div class="flex items-center gap-2 text-xs text-slate-500">
              <span class="inline-block h-2 w-2 rounded-full" :class="status.connected ? 'bg-emerald-500' : 'bg-slate-300'"></span>
              {{ status.status_text }}
              <span v-if="status.virtual_ip" class="font-mono text-indigo-600">· {{ status.virtual_ip }}</span>
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <select
            v-if="status.networks?.length"
            :value="status.config.network_id"
            @change="switchNetwork"
            class="rounded-xl border border-slate-200 bg-transparent px-3 py-2 text-xs font-medium outline-none dark:border-slate-700"
          >
            <option v-for="n in status.networks" :key="n.id" :value="n.id">{{ n.name }} ({{ n.cidr }})</option>
          </select>
          <button @click="refresh" class="rounded-xl border border-slate-200 p-2.5 text-slate-500 hover:bg-slate-50 dark:border-slate-700 dark:hover:bg-slate-800" title="刷新">
            <RefreshCw class="h-4 w-4" />
          </button>
          <button @click="doLogout" class="rounded-xl border border-slate-200 p-2.5 text-slate-500 hover:bg-rose-50 hover:text-rose-600 dark:border-slate-700 dark:hover:bg-rose-950" title="退出登录">
            <LogOut class="h-4 w-4" />
          </button>
          <button
            @click="toggleConnect"
            class="flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-medium text-white transition"
            :class="status.connected ? 'bg-rose-600 hover:bg-rose-700' : 'bg-indigo-600 hover:bg-indigo-700'"
          >
            <Power class="h-4 w-4" />
            {{ status.connected ? '断开连接' : '一键连接' }}
          </button>
        </div>
      </header>

      <!-- Tabs -->
      <div class="mb-5 flex flex-wrap gap-2">
        <button @click="tab = 'overview'" :class="tab === 'overview' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800">
          <Globe class="h-4 w-4" /> 节点与状态
        </button>
        <button @click="tab = 'routes'" :class="tab === 'routes' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800">
          <Network class="h-4 w-4" /> 子网与映射
        </button>
        <button @click="tab = 'settings'" :class="tab === 'settings' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800">
          <SlidersHorizontal class="h-4 w-4" /> 高级设置
        </button>
        <button @click="tab = 'logs'" :class="tab === 'logs' ? 'bg-indigo-600 text-white' : 'bg-white text-slate-600 dark:bg-slate-900 dark:text-slate-300'" class="flex items-center gap-1.5 rounded-xl border border-slate-200 px-4 py-2 text-sm font-medium dark:border-slate-800">
          <Terminal class="h-4 w-4" /> 运行日志
        </button>
      </div>

      <!-- Overview -->
      <div v-if="tab === 'overview'" class="space-y-5">
        <div class="grid gap-4 sm:grid-cols-3">
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">本机 NAT 类型</div>
            <div class="mt-1.5 text-lg font-bold">{{ status.nat_type }}</div>
            <div class="mt-1 truncate text-xs text-slate-400">STUN：{{ status.config.stun_addr || '自动发现' }}</div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">数据面加密</div>
            <div class="mt-1.5 flex items-center gap-1.5 text-sm font-bold text-emerald-600">
              <Shield class="h-4 w-4" /> X25519 + ChaCha20
            </div>
            <div class="mt-1 truncate font-mono text-[11px] text-slate-400">公钥: {{ status.public_key }}</div>
          </div>
          <div class="rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <div class="text-xs text-slate-500">辅助中转</div>
            <div class="mt-1.5 text-lg font-bold" :class="status.relay_available ? 'text-indigo-600' : 'text-slate-500'">
              {{ status.relay_available ? '服务端已开启' : '纯 P2P 模式' }}
            </div>
            <div class="mt-1 text-xs text-slate-400">服务器：{{ status.config.server_url }}</div>
          </div>
        </div>

        <div class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <div class="border-b border-slate-200 px-5 py-3 text-sm font-semibold dark:border-slate-800">对端节点列表</div>
          <table class="w-full text-left text-sm">
            <thead class="bg-slate-50 text-xs text-slate-500 dark:bg-slate-950">
              <tr>
                <th class="px-4 py-2.5">设备</th>
                <th class="px-4 py-2.5">虚拟 IP</th>
                <th class="px-4 py-2.5">通道类型</th>
                <th class="px-4 py-2.5">延迟</th>
                <th class="px-4 py-2.5">速率 (上/下)</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="p in status.peers" :key="p.device_id">
                <td class="px-4 py-3 font-medium">{{ p.name }}</td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.virtual_ip }}</td>
                <td class="px-4 py-3">
                  <span class="rounded-full px-2.5 py-0.5 text-xs font-medium" :class="transportLabel(p.transport).cls">
                    {{ transportLabel(p.transport).text }}
                  </span>
                </td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.rtt_ms != null ? `${p.rtt_ms} ms` : '-' }}</td>
                <td class="px-4 py-3 font-mono text-xs">{{ p.tx_kbps.toFixed(1) }} / {{ p.rx_kbps.toFixed(1) }} KB/s</td>
              </tr>
              <tr v-if="!status.peers.length">
                <td colspan="5" class="px-4 py-8 text-center text-sm text-slate-400">当前网络暂无其他在线设备。在另一台设备登录同一账号即可自动组网。</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>

      <!-- Routes & Port Forwards -->
      <div v-if="tab === 'routes'" class="space-y-5">
        <div class="rounded-2xl border border-slate-200 bg-white p-5 space-y-3 dark:border-slate-800 dark:bg-slate-900">
          <h3 class="font-semibold">子网路由申报（暴露摄像头 / NAS 所在局域网）</h3>
          <div class="flex gap-2">
            <input v-model="newRoute" placeholder="例如：192.168.1.0/24" class="flex-1 rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
            <button @click="addRoute" class="flex items-center gap-1 rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white"><Plus class="h-4 w-4" /> 添加</button>
          </div>
          <div class="flex flex-wrap gap-2">
            <div v-for="(r, idx) in status.config.subnet_routes" :key="r" class="flex items-center gap-2 rounded-xl bg-slate-100 px-3 py-1.5 font-mono text-xs dark:bg-slate-800">
              {{ r }}
              <button @click="removeRoute(idx)" class="text-rose-500"><Trash2 class="h-3.5 w-3.5" /></button>
            </div>
          </div>
        </div>

        <div class="rounded-2xl border border-slate-200 bg-white p-5 space-y-3 dark:border-slate-800 dark:bg-slate-900">
          <h3 class="font-semibold">无虚拟网卡兜底：本地端口映射</h3>
          <div class="grid gap-2 sm:grid-cols-5">
            <input v-model="newFwd.name" placeholder="名称 (如 NAS)" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
            <select v-model="newFwd.protocol" class="rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700">
              <option value="tcp">TCP</option>
              <option value="udp">UDP</option>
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

      <!-- Advanced Settings -->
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
            <label class="mb-1 block text-xs text-slate-500">信令服务端地址</label>
            <input v-model="status.config.server_url" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">STUN 打洞地址</label>
            <input v-model="status.config.stun_addr" placeholder="留空自动从服务端获取" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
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
  </div>
</template>
