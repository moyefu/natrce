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
} from 'lucide-vue-next'

const tab = ref('overview')
const toast = ref('')
const status = ref({
  os: '',
  arch: '',
  connected: false,
  status_text: '未连接',
  virtual_ip: '',
  nat_type: 'unknown',
  relay_available: false,
  public_key: '',
  config: {
    server_url: 'https://natrce.moyefu.cn',
    stun_addr: 'stun.moyefu.cn:3478',
    device_name: '',
    preference: 'auto',
    mtu: 1400,
    network_id: '',
    device_id: '',
    token: '',
    subnet_routes: [],
    port_forwards: [],
  },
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
  }, 3000)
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
  } catch (e) {
    // ignore background polling error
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
    notify('客户端配置已保存')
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
    offline: { text: '离线', cls: 'bg-slate-100 text-slate-500 dark:bg-slate-800 dark:text-slate-400' },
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
    <div
      v-if="toast"
      class="fixed right-5 top-5 z-50 rounded-xl border border-indigo-200 bg-white px-4 py-2 text-sm font-medium text-indigo-700 shadow-lg dark:border-indigo-800 dark:bg-slate-900 dark:text-indigo-300"
    >
      {{ toast }}
    </div>

    <div class="mx-auto max-w-5xl px-4 py-6">
      <!-- Top Header -->
      <header class="mb-6 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
          <div>
            <div class="flex items-center gap-2">
              <h1 class="text-lg font-bold">墨连 MoLian</h1>
              <span class="rounded-full bg-slate-100 px-2 py-0.5 font-mono text-[11px] text-slate-500 dark:bg-slate-800">
                {{ status.os }}/{{ status.arch }}
              </span>
            </div>
            <div class="flex items-center gap-2 text-xs text-slate-500">
              <span class="inline-block h-2 w-2 rounded-full" :class="status.connected ? 'bg-emerald-500' : 'bg-slate-300'"></span>
              {{ status.status_text }}
              <span v-if="status.virtual_ip" class="font-mono text-indigo-600">· {{ status.virtual_ip }}</span>
            </div>
          </div>
        </div>

        <div class="flex items-center gap-2.5">
          <button @click="refresh" class="rounded-xl border border-slate-200 p-2.5 text-slate-500 hover:bg-slate-50 dark:border-slate-700 dark:hover:bg-slate-800">
            <RefreshCw class="h-4 w-4" />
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
          <SlidersHorizontal class="h-4 w-4" /> 服务器与高级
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
            <div class="mt-1 text-xs text-slate-400">当前服务器：{{ status.config.server_url }}</div>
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
            <div class="mt-1 text-xs text-slate-400">公共服默认仅允许打洞直连</div>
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
                <td colspan="5" class="px-4 py-8 text-center text-sm text-slate-400">暂无在线对端节点，请先在「服务器与高级」完成登录与设备绑定后一键连接。</td>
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

      <!-- Settings -->
      <div v-if="tab === 'settings'" class="rounded-2xl border border-slate-200 bg-white p-6 space-y-4 dark:border-slate-800 dark:bg-slate-900">
        <div class="grid gap-4 sm:grid-cols-2">
          <div>
            <label class="mb-1 block text-xs text-slate-500">信令服务端地址（如 https://natrce.moyefu.cn）</label>
            <input v-model="status.config.server_url" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">STUN 打洞地址（双域名填 stun.moyefu.cn:3478）</label>
            <input v-model="status.config.stun_addr" placeholder="留空自动使用信令域名:3478" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">本机设备名称</label>
            <input v-model="status.config.device_name" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm dark:border-slate-700" />
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">网络 ID (Network ID)</label>
            <input v-model="status.config.network_id" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
          </div>
          <div>
            <label class="mb-1 block text-xs text-slate-500">设备 ID (Device ID)</label>
            <input v-model="status.config.device_id" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
          </div>
          <div class="sm:col-span-2">
            <label class="mb-1 block text-xs text-slate-500">登录凭证 Token (JWT)</label>
            <input v-model="status.config.token" type="password" class="w-full rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm dark:border-slate-700" />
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
        <button @click="saveConfig" class="rounded-xl bg-indigo-600 px-5 py-2 text-sm font-medium text-white hover:bg-indigo-700">保存配置</button>
      </div>

      <!-- Logs -->
      <div v-if="tab === 'logs'" class="rounded-2xl border border-slate-200 bg-slate-950 p-4 font-mono text-xs text-emerald-400">
        <div v-if="!logs.length" class="text-slate-500">暂无日志输出...</div>
        <div v-for="(line, i) in logs" :key="i" class="leading-relaxed">{{ line }}</div>
      </div>
    </div>
  </div>
</template>
