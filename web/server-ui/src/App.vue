<script setup>
import { ref, onMounted, computed } from 'vue'
import {
  LayoutDashboard,
  Laptop,
  Network,
  Settings,
  ShieldCheck,
  Users,
  LogOut,
  CheckCircle2,
  XCircle,
  Ban,
  Plus,
  Mail,
  Link2,
  RefreshCw,
} from 'lucide-vue-next'

const token = ref(localStorage.getItem('molian_server_token') || '')
const user = ref(null)
const pubInfo = ref({
  server_mode: 'self_hosted',
  relay_allowed: false,
  allow_register: true,
  require_email_verify: false,
  needs_setup: false,
})

const tab = ref('dashboard')
const authMode = ref('login') // login | register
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
const networks = ref([])
const users = ref([])
const logs = ref([])
const settings = ref({
  server_mode: 'self_hosted',
  allow_relay: false,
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
const newNetName = ref('')
const newNetCidr = ref('10.144.0.0/24')
const inviteResult = ref('')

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
    const [st, devs, nets] = await Promise.all([
      api('/api/dashboard/stats'),
      api('/api/devices'),
      api('/api/networks'),
    ])
    stats.value = st
    devices.value = devs
    networks.value = nets
    if (user.value.role === 'admin') {
      const [s, u, l] = await Promise.all([
        api('/api/admin/settings'),
        api('/api/admin/users'),
        api('/api/admin/audit-logs'),
      ])
      settings.value = s
      users.value = u
      logs.value = l
    }
  } catch (e) {
    token.value = ''
    localStorage.removeItem('molian_server_token')
    user.value = null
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

async function createNet() {
  if (!newNetName.value.trim()) return notify('请输入网络名称')
  try {
    await api('/api/networks', {
      method: 'POST',
      body: JSON.stringify({ name: newNetName.value, cidr: newNetCidr.value }),
    })
    newNetName.value = ''
    notify('虚拟网络已创建')
    await loadAll()
  } catch (e) {
    notify(e.message)
  }
}

async function genInvite(netId) {
  try {
    const res = await api(`/api/networks/${netId}/invites`, { method: 'POST' })
    inviteResult.value = res.token
    notify(`邀请码已生成: ${res.token}`)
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

    <!-- Setup Screen -->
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
          <button :disabled="loading" class="w-full rounded-xl bg-indigo-600 py-2.5 text-sm font-medium text-white transition hover:bg-indigo-700">
            完成初始化并进入面板
          </button>
        </form>
      </div>
    </div>

    <!-- Auth Screen -->
    <div v-else-if="!user" class="flex min-h-screen items-center justify-center p-4">
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-8 shadow-sm dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center justify-between">
          <div class="flex items-center gap-3">
            <div class="flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-600 text-lg font-bold text-white">墨</div>
            <div>
              <h1 class="text-xl font-bold">墨连 MoLian</h1>
              <p class="text-xs text-slate-500">服务端管理控制台</p>
            </div>
          </div>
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

    <!-- Main Dashboard -->
    <div v-else class="flex min-h-screen">
      <aside class="w-60 shrink-0 border-r border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
        <div class="mb-6 flex items-center gap-3 px-2">
          <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-600 font-bold text-white">墨</div>
          <div>
            <div class="font-bold leading-tight">墨连 MoLian</div>
            <div class="text-[11px] text-slate-500">{{ isPublic ? 'natrce.moyefu.cn · 纯P2P' : '自建服务端' }}</div>
          </div>
        </div>
        <nav class="space-y-1 text-sm">
          <button @click="tab = 'dashboard'" :class="tab === 'dashboard' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <LayoutDashboard class="h-4 w-4" /> 概览仪表盘
          </button>
          <button @click="tab = 'devices'" :class="tab === 'devices' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Laptop class="h-4 w-4" /> 设备与审批
            <span v-if="stats.pending_devices" class="ml-auto rounded-full bg-amber-100 px-2 py-0.5 text-[11px] text-amber-700 dark:bg-amber-950 dark:text-amber-300">{{ stats.pending_devices }}</span>
          </button>
          <button @click="tab = 'networks'" :class="tab === 'networks' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Network class="h-4 w-4" /> 虚拟网络
          </button>
          <button v-if="isAdmin" @click="tab = 'users'" :class="tab === 'users' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Users class="h-4 w-4" /> 用户管理
          </button>
          <button v-if="isAdmin" @click="tab = 'settings'" :class="tab === 'settings' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <Settings class="h-4 w-4" /> 系统与 SMTP
          </button>
          <button v-if="isAdmin" @click="tab = 'audit'" :class="tab === 'audit' ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'" class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 font-medium">
            <ShieldCheck class="h-4 w-4" /> 审计日志
          </button>
        </nav>

        <div class="mt-8 border-t border-slate-200 pt-4 text-xs dark:border-slate-800">
          <div class="mb-2 px-2 font-medium text-slate-700 dark:text-slate-300">{{ user.username }} ({{ user.role }})</div>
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
              tab === 'devices' ? '设备审批与固定虚拟 IP' :
              tab === 'networks' ? '虚拟网络与跨账号邀请' :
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
              <div class="mt-1 text-xs text-slate-400">网络总数 {{ stats.total_networks }}</div>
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
              <div v-for="(cnt, k) in stats.nat_distribution" :key="k" class="rounded-xl bg-slate-100 px-3 py-2 text-xs font-medium dark:bg-slate-800">
                {{ k }}: <span class="font-bold text-indigo-600">{{ cnt }}</span>
              </div>
            </div>
          </div>
        </div>

        <!-- Devices -->
        <div v-if="tab === 'devices'" class="overflow-hidden rounded-2xl border border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900">
          <table class="w-full text-left text-sm">
            <thead class="border-b border-slate-200 bg-slate-50 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950">
              <tr>
                <th class="px-4 py-3">设备名称</th>
                <th class="px-4 py-3">平台</th>
                <th class="px-4 py-3">虚拟 IP</th>
                <th class="px-4 py-3">NAT 类型</th>
                <th class="px-4 py-3">状态</th>
                <th class="px-4 py-3">操作</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-slate-100 dark:divide-slate-800">
              <tr v-for="d in devices" :key="d.id">
                <td class="px-4 py-3 font-medium">
                  <span class="mr-2 inline-block h-2 w-2 rounded-full" :class="d.online ? 'bg-emerald-500' : 'bg-slate-300'"></span>
                  {{ d.name }}
                </td>
                <td class="px-4 py-3 text-xs text-slate-500">{{ d.os }}/{{ d.arch }}</td>
                <td class="px-4 py-3 font-mono text-xs">
                  {{ d.virtual_ip }}
                  <span v-if="d.is_fixed_ip" class="ml-1 rounded bg-indigo-50 px-1.5 py-0.5 text-[10px] text-indigo-600 dark:bg-indigo-950">固定</span>
                </td>
                <td class="px-4 py-3 text-xs">{{ d.last_nat_type }}</td>
                <td class="px-4 py-3">
                  <span class="rounded-full px-2 py-0.5 text-xs font-medium" :class="{
                    'bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300': d.approval_status === 'approved',
                    'bg-amber-50 text-amber-700 dark:bg-amber-950 dark:text-amber-300': d.approval_status === 'pending',
                    'bg-rose-50 text-rose-700 dark:bg-rose-950 dark:text-rose-300': d.approval_status === 'rejected' || d.approval_status === 'blocked'
                  }">{{ d.approval_status }}</span>
                </td>
                <td class="px-4 py-3">
                  <div class="flex items-center gap-2 text-xs">
                    <button @click="approve(d.id, 'approved')" class="flex items-center gap-1 rounded-lg bg-emerald-50 px-2 py-1 text-emerald-700 hover:bg-emerald-100"><CheckCircle2 class="h-3.5 w-3.5" /> 通过</button>
                    <button @click="approve(d.id, 'rejected')" class="flex items-center gap-1 rounded-lg bg-amber-50 px-2 py-1 text-amber-700 hover:bg-amber-100"><XCircle class="h-3.5 w-3.5" /> 拒绝</button>
                    <button @click="approve(d.id, 'blocked')" class="flex items-center gap-1 rounded-lg bg-rose-50 px-2 py-1 text-rose-700 hover:bg-rose-100"><Ban class="h-3.5 w-3.5" /> 封禁</button>
                    <button @click="bindIp(d)" class="rounded-lg border border-slate-200 px-2 py-1 hover:bg-slate-50 dark:border-slate-700">固定IP</button>
                  </div>
                </td>
              </tr>
              <tr v-if="!devices.length">
                <td colspan="6" class="px-4 py-8 text-center text-sm text-slate-400">暂无注册设备</td>
              </tr>
            </tbody>
          </table>
        </div>

        <!-- Networks -->
        <div v-if="tab === 'networks'" class="space-y-4">
          <div class="flex flex-wrap items-center gap-3 rounded-2xl border border-slate-200 bg-white p-4 dark:border-slate-800 dark:bg-slate-900">
            <input v-model="newNetName" placeholder="新建网络名称（例如：家庭NAS / 联机房间）" class="flex-1 rounded-xl border border-slate-300 bg-transparent px-3 py-2 text-sm outline-none focus:border-indigo-500 dark:border-slate-700" />
            <input v-model="newNetCidr" placeholder="网段 CIDR" class="w-40 rounded-xl border border-slate-300 bg-transparent px-3 py-2 font-mono text-sm outline-none focus:border-indigo-500 dark:border-slate-700" />
            <button @click="createNet" class="flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-sm font-medium text-white hover:bg-indigo-700"><Plus class="h-4 w-4" /> 创建网络</button>
          </div>
          <div v-if="inviteResult" class="rounded-xl border border-indigo-200 bg-indigo-50 p-3 text-xs text-indigo-800 dark:border-indigo-900 dark:bg-indigo-950 dark:text-indigo-200">
            最新跨账号邀请码：<span class="font-mono font-bold">{{ inviteResult }}</span>（7 天内有效，最多使用 10 次）
          </div>
          <div class="grid gap-4 md:grid-cols-2">
            <div v-for="n in networks" :key="n.id" class="rounded-2xl border border-slate-200 bg-white p-5 dark:border-slate-800 dark:bg-slate-900">
              <div class="flex items-start justify-between">
                <div>
                  <div class="font-bold">{{ n.name }}</div>
                  <div class="mt-1 font-mono text-xs text-slate-500">网段：{{ n.cidr }}</div>
                </div>
                <button @click="genInvite(n.id)" class="flex items-center gap-1 rounded-lg border border-indigo-200 px-2.5 py-1 text-xs font-medium text-indigo-600 hover:bg-indigo-50 dark:border-indigo-800">
                  <Link2 class="h-3.5 w-3.5" /> 生成邀请码
                </button>
              </div>
              <div class="mt-3 flex gap-2 text-xs">
                <span class="rounded-full bg-slate-100 px-2.5 py-0.5 dark:bg-slate-800">{{ n.require_approval ? '新设备需审批' : '自动放行' }}</span>
                <span class="rounded-full bg-slate-100 px-2.5 py-0.5 dark:bg-slate-800">{{ n.allow_relay && !isPublic ? '允许辅助中转' : '仅 P2P 直连' }}</span>
              </div>
            </div>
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
            <h3 class="font-semibold">运行策略与中转开关</h3>
            <label class="flex items-center justify-between text-sm">
              <div>
                <div class="font-medium">打洞失败辅助中转</div>
                <div class="text-xs text-slate-500">{{ isPublic ? '当前为公共模式 (natrce.moyefu.cn)，系统强制禁用中转，仅 P2P 直连可用' : '自建模式下可开启，中转仍保持 X25519+ChaCha20-Poly1305 端到端加密' }}</div>
              </div>
              <input type="checkbox" v-model="settings.allow_relay" :disabled="isPublic" class="h-4 w-4 accent-indigo-600" />
            </label>
            <label class="flex items-center justify-between text-sm">
              <span>允许开放注册</span>
              <input type="checkbox" v-model="settings.allow_register" class="h-4 w-4 accent-indigo-600" />
            </label>
            <label class="flex items-center justify-between text-sm">
              <span>注册强制验证邮箱验证码</span>
              <input type="checkbox" v-model="settings.require_email_verify" class="h-4 w-4 accent-indigo-600" />
            </label>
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
