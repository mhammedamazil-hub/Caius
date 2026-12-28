package dev.caius.android

import android.app.Application
import android.os.Handler
import android.os.Looper
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap

/** Holds what outlives a screen: the vault, the Rust side and the paired computer. */
class CaiusApplication : Application(), RemoteBridge.Listener {
    lateinit var vault: KeyVault
        private set

    /** The screen in front. Called on the main thread. */
    var onEvent: ((JSONObject) -> Unit)? = null
    var online = false
        private set
    private val main = Handler(Looper.getMainLooper())

    /** Composio keys being checked, by request. Null means "remove". */
    private val keys = ConcurrentHashMap<String, String>()

    var computer: String?
        get() = getSharedPreferences("caius", MODE_PRIVATE).getString("computer", null)
        set(value) = getSharedPreferences("caius", MODE_PRIVATE).edit().putString("computer", value).apply()

    override fun onCreate() {
        super.onCreate()
        vault = KeyVault(this)
        RemoteBridge.nativeInit(filesDir.path, "default", vault.deviceKey(), this, this)
        vault.get(KeyVault.COMPOSIO)?.let {
            val restore = JSONObject().put("action", "composio_restore").put("key", String(it))
            RemoteBridge.nativeLocalAsk("restore", restore.toString())
        }
    }

    /** Send a request of the page. Keys are noted here and stored only once Composio accepts them. */
    fun ask(id: String, message: String, local: Boolean) {
        if (!local) return RemoteBridge.nativeAsk(id, message)
        val m = JSONObject(message)
        if (m.optString("type") == "composio_key") keys[id] = if (m.isNull("key")) "" else m.optString("key").trim()
        RemoteBridge.nativeLocalAsk(id, message)
    }

    override fun emit(event: String) {
        val e = runCatching { JSONObject(event) }.getOrNull() ?: return
        when (e.optString("kind")) {
            "reply" -> keys.remove(e.optString("request"))?.let { key ->
                if (e.optBoolean("ok")) {
                    if (key.isEmpty()) vault.remove(KeyVault.COMPOSIO) else vault.put(KeyVault.COMPOSIO, key.toByteArray())
                }
            }
            "connect_result" -> online = e.optBoolean("ok")
            "disconnected" -> online = false
        }
        main.post { onEvent?.invoke(e) }
    }
}
