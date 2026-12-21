package cn.moyefu.molian

import android.app.Activity
import android.content.Intent
import android.net.VpnService
import android.os.Bundle
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity

/**
 * 墨连 (MoLian) Android 主界面
 * 提供服务器地址 / 8 位房间号输入与一键启动系统 VPN 服务。
 */
class MainActivity : AppCompatActivity() {
    private val vpnReqCode = 1001
    private lateinit var serverInput: EditText
    private lateinit var roomInput: EditText
    private lateinit var statusText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48, 80, 48, 48)
        }

        val title = TextView(this).apply {
            text = "墨连 MoLian"
            textSize = 24f
        }
        statusText = TextView(this).apply {
            text = if (NativeBridge.isRunning()) "状态：运行中" else "状态：未连接"
            textSize = 14f
            setPadding(0, 16, 0, 32)
        }
        serverInput = EditText(this).apply {
            hint = "信令服务器地址"
            setText("https://natrce.moyefu.cn")
        }
        roomInput = EditText(this).apply {
            hint = "8 位纯数字房间号"
        }
        val connectBtn = Button(this).apply {
            text = "启动 VPN 连接"
            setOnClickListener { requestAndStartVpn() }
        }
        val stopBtn = Button(this).apply {
            text = "断开连接"
            setOnClickListener {
                stopService(Intent(this@MainActivity, MoLianVpnService::class.java))
                statusText.text = "状态：已断开"
            }
        }

        layout.addView(title)
        layout.addView(statusText)
        layout.addView(serverInput)
        layout.addView(roomInput)
        layout.addView(connectBtn)
        layout.addView(stopBtn)
        setContentView(layout)
    }

    private fun requestAndStartVpn() {
        val code = roomInput.text.toString().trim()
        if (code.length != 8 || !code.all { it.isDigit() }) {
            Toast.makeText(this, "请输入 8 位纯数字房间号", Toast.LENGTH_SHORT).show()
            return
        }
        val prepare = VpnService.prepare(this)
        if (prepare != null) {
            startActivityForResult(prepare, vpnReqCode)
        } else {
            startMoLianVpn()
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == vpnReqCode && resultCode == Activity.RESULT_OK) {
            startMoLianVpn()
        }
    }

    private fun startMoLianVpn() {
        val intent = Intent(this, MoLianVpnService::class.java).apply {
            putExtra("server_url", serverInput.text.toString().trim())
            putExtra("room_code", roomInput.text.toString().trim())
        }
        startService(intent)
        statusText.text = "状态：已启动 (${roomInput.text.toString().trim()})"
    }
}
