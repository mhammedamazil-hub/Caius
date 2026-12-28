package dev.caius.android

import android.content.Context

/** The Rust side, in rust/apps/caius-android. Names and types must match its exports. */
object RemoteBridge {
    /** Called from Rust on its own threads. */
    interface Listener {
        fun emit(event: String)
    }

    init {
        System.loadLibrary("caius_android")
    }

    @JvmStatic external fun nativeInit(filesDir: String, relay: String, key: ByteArray, application: Context, listener: Listener): Boolean
    @JvmStatic external fun nativePair(code: String, computer: String, device: String)
    @JvmStatic external fun nativeCancelPair()
    @JvmStatic external fun nativeConnect(computer: String)
    @JvmStatic external fun nativeDisconnect()
    /** Answered by the paired computer. */
    @JvmStatic external fun nativeAsk(request: String, message: String)
    /** Answered on this phone. */
    @JvmStatic external fun nativeLocalAsk(request: String, message: String)
}
