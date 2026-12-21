package cn.moyefu.molian

import android.content.Intent
import android.net.VpnService
import android.os.ParcelFileDescriptor

/**
 * 墨连 (MoLian) Android VpnService 壳工程
 * 负责向系统申请 VPN 权限、创建虚拟网卡 TUN fd，并透传给 Rust 核心 libmolian_ffi.so。
 */
class MoLianVpnService : VpnService() {
    private var tunInterface: ParcelFileDescriptor? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val virtualIp = intent?.getStringExtra("virtual_ip") ?: "10.144.0.2"
        val serverUrl = intent?.getStringExtra("server_url") ?: "https://natrce.moyefu.cn"
        val roomCode = intent?.getStringExtra("room_code") ?: ""

        if (tunInterface == null) {
            val builder = Builder()
                .setSession("墨连 MoLian")
                .addAddress(virtualIp, 24)
                .setMtu(1400)
                .addRoute("10.144.0.0", 24)

            tunInterface = builder.establish()
            val fd = tunInterface?.fd ?: -1
            if (fd >= 0) {
                NativeBridge.startVpn(fd, serverUrl, roomCode)
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        NativeBridge.stopVpn()
        tunInterface?.close()
        tunInterface = null
        super.onDestroy()
    }
}

object NativeBridge {
    init {
        System.loadLibrary("molian_ffi")
    }

    external fun startVpn(tunFd: Int, serverUrl: String, roomCode: String): Int
    external fun stopVpn()
    external fun isRunning(): Boolean
    external fun generatePublicKey(): String
}
