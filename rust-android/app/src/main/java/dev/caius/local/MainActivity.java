package dev.caius.local;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ContentValues;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import android.view.ViewGroup;
import android.webkit.DownloadListener;
import android.webkit.PermissionRequest;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Toast;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.List;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * The Android window for Caius. It holds only what the Android system needs: a WebView for the
 * Rust interface, the Keystore key, the microphone prompt, the file picker and Downloads.
 * Every feature — models, keys, Composio, Cowork, projects, artifacts — runs in Rust on this phone.
 */
public class MainActivity extends Activity {
    static {
        System.loadLibrary("caius_android");
    }

    private native int startServer(String filesDir, String masterKey, String uiDir);

    private static final int FILE_REQUEST = 40;
    private static final int MIC_REQUEST = 41;
    private WebView web;
    private int port = -1;
    private ValueCallback<Uri[]> fileCallback;
    private PermissionRequest micCallback;
    private boolean started = false;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        openWeb();
        if (!started) {
            started = true;
            Thread boot = new Thread(this::boot, "caius-boot");
            boot.start();
        }
        routeIntent(getIntent());
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 42);
        }
    }

    private void openWeb() {
        web = new WebView(this);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setDatabaseEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setAllowFileAccess(true);
        s.setAllowContentAccess(true);
        s.setSupportMultipleWindows(false);
        s.setJavaScriptCanOpenWindowsAutomatically(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_ALWAYS_ALLOW);
        s.setUserAgentString(s.getUserAgentString() + " CaiusAndroid");
        web.setBackgroundColor(0xFF0A0B10);

        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return keepExternal(request.getUrl());
            }

            @Override
            @SuppressWarnings("deprecation")
            public boolean shouldOverrideUrlLoading(WebView view, String url) {
                return keepExternal(Uri.parse(url));
            }
        });

        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
                if (fileCallback != null) fileCallback.onReceiveValue(null);
                fileCallback = callback;
                try {
                    Intent pick = new Intent(Intent.ACTION_GET_CONTENT);
                    pick.addCategory(Intent.CATEGORY_OPENABLE);
                    String[] accept = params.getAcceptTypes();
                    String type = "*/*";
                    if (accept != null && accept.length == 1 && accept[0] != null && !accept[0].isEmpty()) {
                        type = accept[0].contains("image") ? "image/*" : accept[0];
                    }
                    pick.setType(type);
                    if (params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE) {
                        pick.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                    }
                    startActivityForResult(Intent.createChooser(pick, "Choose a file"), FILE_REQUEST);
                    return true;
                } catch (Exception e) {
                    fileCallback = null;
                    callback.onReceiveValue(null);
                    return false;
                }
            }

            @Override
            public void onPermissionRequest(PermissionRequest request) {
                boolean wantsMic = false;
                for (String r : request.getResources()) {
                    if (PermissionRequest.RESOURCE_AUDIO_CAPTURE.equals(r)) wantsMic = true;
                }
                if (!wantsMic) {
                    runOnUiThread(request::deny);
                    return;
                }
                if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                    runOnUiThread(() -> request.grant(new String[]{PermissionRequest.RESOURCE_AUDIO_CAPTURE}));
                } else {
                    micCallback = request;
                    runOnUiThread(() -> requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, MIC_REQUEST));
                }
            }
        });

        web.setDownloadListener(new DownloadListener() {
            @Override
            public void onDownloadStart(String url, String userAgent, String contentDisposition, String mimetype, long contentLength) {
                Thread t = new Thread(() -> saveDownload(url, mimetype, contentDisposition));
                t.start();
            }
        });

        web.setLayoutParams(new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(web);
        getWindow().getDecorView().setBackgroundColor(0xFF0A0B10);
    }

    private boolean keepExternal(Uri uri) {
        if (uri == null) return false;
        String scheme = uri.getScheme();
        String host = uri.getHost();
        if ("caius".equals(scheme)) {
            routeIntent(new Intent(Intent.ACTION_VIEW, uri));
            return true;
        }
        if ("http".equals(scheme) && ("127.0.0.1".equals(host) || "localhost".equals(host)) && port > 0 && uri.getPort() == port) {
            return false;
        }
        try {
            openUrl(uri.toString());
        } catch (Exception ignored) {
        }
        return true;
    }

    /** Opens a link in the phone's browser. Called from the Rust backend. */
    public void openUrl(String url) {
        runOnUiThread(() -> {
            try {
                Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                startActivity(i);
            } catch (ActivityNotFoundException e) {
                Toast.makeText(this, "No browser app found.", Toast.LENGTH_SHORT).show();
            }
        });
    }

    /** Opens Android's own share sheet. Called from the Rust backend. */
    public void shareText(String title, String text) {
        runOnUiThread(() -> {
            try {
                Intent send = new Intent(Intent.ACTION_SEND);
                send.setType("text/plain");
                send.putExtra(Intent.EXTRA_SUBJECT, title);
                send.putExtra(Intent.EXTRA_TEXT, text);
                startActivity(Intent.createChooser(send, title));
            } catch (Exception e) {
                Toast.makeText(this, "Could not open sharing.", Toast.LENGTH_SHORT).show();
            }
        });
    }

    private void boot() {
        File files = getFilesDir();
        File ui = new File(files, "ui");
        try {
            String stamp = readAssetText("ui/stamp.txt");
            File stampFile = new File(ui, ".stamp");
            String have = readFile(stampFile);
            if (stamp != null && !stamp.trim().equals(have.trim())) {
                deleteRecursive(ui);
                copyAsset("ui", ui);
                writeFile(stampFile, stamp.trim());
            }
            final int foundPort = startServer(files.getAbsolutePath(), masterKeyBase64(), ui.getAbsolutePath());
            if (foundPort <= 0) {
                runOnUiThread(() -> Toast.makeText(this, "Caius could not start its local server.", Toast.LENGTH_LONG).show());
                return;
            }
            runOnUiThread(() -> {
                port = foundPort;
                web.loadUrl("http://127.0.0.1:" + foundPort + "/");
            });
        } catch (Exception e) {
            runOnUiThread(() -> Toast.makeText(this, "Could not unpack Caius: " + e.getMessage(), Toast.LENGTH_LONG).show());
        }
    }

    private void routeIntent(Intent intent) {
        if (intent == null || port <= 0) return;
        Uri data = intent.getData();
        if (data != null && "caius".equals(data.getScheme()) && "composio".equals(data.getHost())) {
            // Older custom-scheme redirects carry code and state.
            String code = data.getQueryParameter("code");
            String state = data.getQueryParameter("state");
            if (code != null && state != null) {
                final String body = "{\"code\":\"" + jsonSafe(code) + "\",\"state\":\"" + jsonSafe(state) + "\"}";
                final int p = port;
                new Thread(() -> postLoopback(p, "/api/cloud/composio/finish", body)).start();
            }
        }
    }

    private static String jsonSafe(String s) {
        return s.replace("\\", "\\\\").replace("\"", "\\\"");
    }

    private void postLoopback(int p, String path, String body) {
        try {
            java.net.HttpURLConnection c = (java.net.HttpURLConnection) new java.net.URL("http://127.0.0.1:" + p + path).openConnection();
            c.setRequestMethod("POST");
            c.setDoOutput(true);
            c.setRequestProperty("Content-Type", "application/json");
            c.setRequestProperty("x-caius", "1");
            c.getOutputStream().write(body.getBytes(StandardCharsets.UTF_8));
            c.getInputStream().close();
        } catch (Exception ignored) {
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        routeIntent(intent);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (web == null) {
            moveTaskToBack(true);
            return;
        }
        web.evaluateJavascript("(window.caiusBack && window.caiusBack()) ? '1' : '0'", value -> {
            if (value == null || value.contains("0") || value.contains("null")) {
                moveTaskToBack(true);
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == FILE_REQUEST) {
            ValueCallback<Uri[]> cb = fileCallback;
            fileCallback = null;
            if (cb == null) return;
            if (resultCode != RESULT_OK || data == null) {
                cb.onReceiveValue(null);
            } else {
                List<Uri> uris = new ArrayList<>();
                if (data.getClipData() != null) {
                    for (int i = 0; i < data.getClipData().getItemCount(); i++) {
                        uris.add(data.getClipData().getItemAt(i).getUri());
                    }
                } else if (data.getData() != null) {
                    uris.add(data.getData());
                }
                cb.onReceiveValue(uris.toArray(new Uri[0]));
            }
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == MIC_REQUEST) {
            PermissionRequest cb = micCallback;
            micCallback = null;
            if (cb != null) {
                boolean ok = grantResults != null && grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED;
                if (ok) cb.grant(new String[]{PermissionRequest.RESOURCE_AUDIO_CAPTURE});
                else cb.deny();
            }
        }
    }

    @Override
    protected void onDestroy() {
        // Keep the Rust engine running when the user only switches apps: MainActivity is singleTask.
        super.onDestroy();
    }

    // ---- Downloads (data: links made by the Rust interface) -> the phone's Downloads folder

    private void saveDownload(String url, String mimetype, String disposition) {
        String name = "caius-file";
        try {
            if (disposition != null && disposition.contains("filename=")) {
                name = disposition.replaceAll(".*filename=\\\"?([^\\\";]+)\\\"?.*", "$1");
            }
            if (!url.startsWith("data:")) {
                show("This download needs a link.");
                return;
            }
            int comma = url.indexOf(',');
            if (comma < 0) return;
            String header = url.substring(5, comma);
            String rest = url.substring(comma + 1);
            byte[] bytes;
            if (header.contains(";base64")) {
                bytes = Base64.decode(rest, Base64.DEFAULT);
            } else {
                bytes = java.net.URLDecoder.decode(rest, "UTF-8").getBytes(StandardCharsets.UTF_8);
            }
            if (mimetype != null && !mimetype.isEmpty()) {
                String ext = mimetype.contains("html") ? ".html" : mimetype.contains("markdown") ? ".md" : mimetype.contains("svg") ? ".svg" : mimetype.contains("plain") ? ".txt" : null;
                if (ext != null && !name.contains(".")) name = name + ext;
            }
            name = name.replaceAll("[\\\\/:*?\"<>|]", "_");
            saveToDownloads(name, mimetype == null ? "application/octet-stream" : mimetype, bytes);
        } catch (Exception e) {
            show("Could not save this file.");
        }
    }

    private void saveToDownloads(String name, String mime, byte[] bytes) throws Exception {
        if (Build.VERSION.SDK_INT >= 29) {
            ContentValues v = new ContentValues();
            v.put(MediaStore.Downloads.DISPLAY_NAME, name);
            v.put(MediaStore.Downloads.MIME_TYPE, mime);
            v.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/Caius");
            Uri dest = getContentResolver().insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
            if (dest == null) throw new Exception("MediaStore");
            try (OutputStream out = getContentResolver().openOutputStream(dest)) {
                out.write(bytes);
            }
            show("Saved to Downloads/Caius: " + name);
        } else {
            File dir = new File(getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), "Caius");
            if (!dir.exists()) dir.mkdirs();
            try (OutputStream out = new FileOutputStream(new File(dir, name))) {
                out.write(bytes);
            }
            show("Saved: " + name);
        }
    }

    private void show(String s) {
        runOnUiThread(() -> Toast.makeText(this, s, Toast.LENGTH_LONG).show());
    }

    // ---- Keystore: a hardware-protected key that unlocks only our local vault key

    private String masterKeyBase64() {
        SharedPreferences prefs = getSharedPreferences("caius_keys", MODE_PRIVATE);
        try {
            KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
            ks.load(null);
            if (!ks.containsAlias("caius_master")) {
                KeyGenerator gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
                gen.init(new KeyGenParameterSpec.Builder("caius_master", KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setKeySize(256)
                        .build());
                gen.generateKey();
            }
            SecretKey key = (SecretKey) ks.getKey("caius_master", null);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            String wrapped = prefs.getString("wrapped", null);
            if (wrapped != null) {
                byte[] both = Base64.decode(wrapped, Base64.NO_WRAP);
                cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, both, 0, 12));
                byte[] raw = cipher.doFinal(both, 12, both.length - 12);
                return Base64.encodeToString(raw, Base64.NO_WRAP);
            }
            byte[] raw = new byte[32];
            new SecureRandom().nextBytes(raw);
            cipher.init(Cipher.ENCRYPT_MODE, key);
            byte[] sealed = cipher.doFinal(raw);
            byte[] both = new byte[cipher.getIV().length + sealed.length];
            System.arraycopy(cipher.getIV(), 0, both, 0, cipher.getIV().length);
            System.arraycopy(sealed, 0, both, cipher.getIV().length, sealed.length);
            prefs.edit().putString("wrapped", Base64.encodeToString(both, Base64.NO_WRAP)).commit();
            return Base64.encodeToString(raw, Base64.NO_WRAP);
        } catch (Exception e) {
            // If this device has no working Keystore, fall back to a file in our private sandbox.
            try {
                File f = new File(getFilesDir(), ".mk");
                if (f.exists()) {
                    byte[] b = java.nio.file.Files.readAllBytes(f.toPath());
                    if (b.length == 32) return Base64.encodeToString(b, Base64.NO_WRAP);
                }
                byte[] b = new byte[32];
                new SecureRandom().nextBytes(b);
                try (FileOutputStream out = new FileOutputStream(f)) {
                    out.write(b);
                }
                return Base64.encodeToString(b, Base64.NO_WRAP);
            } catch (Exception ignored) {
                return Base64.encodeToString(new byte[32], Base64.NO_WRAP);
            }
        }
    }

    // ---- Assets -> private folder (where the Rust server serves the UI from)

    private void copyAsset(String assetPath, File dest) throws Exception {
        try (InputStream in = getAssets().open(assetPath)) {
            if (!dest.getParentFile().exists()) dest.getParentFile().mkdirs();
            try (OutputStream out = new FileOutputStream(dest)) {
                byte[] buf = new byte[64 * 1024];
                int n;
                while ((n = in.read(buf)) != -1) out.write(buf, 0, n);
            }
        } catch (java.io.IOException e) {
            String[] children = getAssets().list(assetPath);
            if (children == null || children.length == 0) throw e;
            dest.mkdirs();
            for (String child : children) {
                copyAsset(assetPath + "/" + child, new File(dest, child));
            }
        }
    }

    private String readAssetText(String path) {
        try (InputStream in = getAssets().open(path)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            int n;
            while ((n = in.read(buf)) != -1) out.write(buf, 0, n);
            return out.toString("UTF-8");
        } catch (Exception e) {
            return null;
        }
    }

    private static String readFile(File f) {
        try {
            if (!f.exists()) return "";
            byte[] b = new byte[(int) Math.min(Integer.MAX_VALUE, f.length())];
            try (java.io.FileInputStream in = new java.io.FileInputStream(f)) {
                int n = in.read(b);
                return new String(b, 0, Math.max(n, 0), StandardCharsets.UTF_8);
            }
        } catch (Exception e) {
            return "";
        }
    }

    private static void writeFile(File f, String text) throws Exception {
        try (FileOutputStream out = new FileOutputStream(f)) {
            out.write(text.getBytes(StandardCharsets.UTF_8));
        }
    }

    private static void deleteRecursive(File f) {
        if (!f.exists()) return;
        if (f.isDirectory()) {
            File[] all = f.listFiles();
            if (all != null) for (File c : all) deleteRecursive(c);
        }
        f.delete();
    }


}
