package dev.caius.android

import android.app.Activity
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import com.google.zxing.integration.android.IntentIntegrator
import org.json.JSONObject

/** The first screen: scan the code the computer shows, then compare six digits. */
class PairActivity : Activity() {
    private val app get() = application as CaiusApplication
    private lateinit var text: TextView
    private lateinit var digits: TextView
    private lateinit var error: TextView
    private lateinit var start: LinearLayout
    private lateinit var stop: Button

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    private fun words(size: Float, color: Int, what: String = "") = TextView(this).apply {
        text = what
        textSize = size
        setTextColor(getColor(color))
        gravity = Gravity.CENTER
        layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { bottomMargin = dp(10) }
    }

    private fun button(what: String, strong: Boolean, run: () -> Unit) = Button(this).apply {
        text = what
        isAllCaps = false
        textSize = 15f
        stateListAnimator = null
        if (strong) setBackgroundResource(R.drawable.button) else setBackgroundColor(0)
        setTextColor(getColor(if (strong) R.color.on_accent else R.color.accent))
        layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, dp(46)).apply { topMargin = dp(8) }
        setOnClickListener { run() }
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        text = words(15f, R.color.soft)
        digits = words(38f, R.color.ink).apply { letterSpacing = .14f }
        error = words(14f, R.color.danger).apply { accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        val paste = EditText(this).apply { hint = "caius-pair:…"; textSize = 14f; maxLines = 3; visibility = View.GONE }
        val use = button("Connect with this code", true) { pair(paste.text.toString()) }.apply { visibility = View.GONE }
        start = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(button("Scan the QR code", true, ::scan))
            addView(button("Paste a code instead", false) { paste.visibility = View.VISIBLE; use.visibility = View.VISIBLE })
            addView(paste)
            addView(use)
        }
        stop = button("Cancel", false) { RemoteBridge.nativeCancelPair(); show() }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(28), dp(48), dp(28), dp(28))
            addView(ImageView(context).apply { setImageResource(R.drawable.flame); setPadding(0, 0, 0, dp(18)) })
            addView(words(23f, R.color.ink, "Connect to your computer"))
            addView(text)
            addView(digits)
            addView(error)
            addView(start)
            addView(stop)
        }
        setContentView(ScrollView(this).apply { isFillViewport = true; fitsSystemWindows = true; addView(column) })
        show()
        intent.getStringExtra(CODE)?.let(::pair)
    }

    private fun show(problem: String = "") {
        text.text = "Caius works on your computer and you control it from here.\n\n" +
            "On the computer, open Caius, then Settings, Capabilities, Remote control, and press “Show a QR code”."
        digits.visibility = View.GONE
        error.text = problem
        start.visibility = View.VISIBLE
        stop.visibility = View.GONE
    }

    private fun scan() {
        IntentIntegrator(this)
            .setDesiredBarcodeFormats(IntentIntegrator.QR_CODE)
            .setPrompt("Point at the code on your computer")
            .setBeepEnabled(false)
            .setOrientationLocked(false)
            .initiateScan()
    }

    @Deprecated("The scanner library still answers this way")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        val scanned = IntentIntegrator.parseActivityResult(request, result, data)
        if (scanned == null) return super.onActivityResult(request, result, data)
        scanned.contents?.let(::pair)
    }

    private fun pair(code: String) {
        if (!code.trim().startsWith("caius-pair:")) return show("This is not a Caius code. Use the one under Remote control.")
        text.text = "Reaching your computer…"
        error.text = ""
        start.visibility = View.GONE
        stop.visibility = View.VISIBLE
        RemoteBridge.nativePair(code.trim(), COMPUTER, "${Build.MANUFACTURER} ${Build.MODEL}".take(60))
    }

    private fun event(e: JSONObject) {
        when (e.optString("kind")) {
            "pairing_check" -> {
                text.text = "Does your computer show the same number? Then confirm it there."
                digits.text = e.optString("code")
                digits.visibility = View.VISIBLE
            }
            "pair_result" ->
                if (e.optBoolean("ok")) {
                    app.computer = COMPUTER
                    startActivity(Intent(this, MainActivity::class.java))
                    finish()
                } else {
                    show(e.optString("error").ifEmpty { "Pairing did not work. Show a new code and try again." })
                }
        }
    }

    override fun onStart() {
        super.onStart()
        app.onEvent = ::event
    }

    companion object {
        const val CODE = "code"
        private const val COMPUTER = "My computer"
    }
}
