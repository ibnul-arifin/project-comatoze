package com.comatoze;

import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ApplicationInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.ViewGroup;
import android.webkit.JavascriptInterface;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.util.HashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Manager Comatoze: WebView yang memuat webroot modul (index.html) langsung dari /data/adb/modules/ultrapower/webroot
 * lewat root, dengan jembatan `ksu` yang kompatibel (exec + getPackagesInfo + ksu://icon/<paket>).
 * Jadi tidak perlu lagi KsuWebUI.
 */
public class MainActivity extends Activity {
    private static final String HOST = "comatoze.local";
    private WebView wv;
    private boolean checking = false;
    private FrameLayout rootView;
    private final ExecutorService pool = Executors.newCachedThreadPool();
    private final Handler ui = new Handler(Looper.getMainLooper());

    @Override
    protected void onCreate(Bundle b) {
        super.onCreate(b);
        try { // ikon & judul di layar Recent: pakai ikon baru (bukan ikon lama dari cache peluncur)
            Bitmap ic = android.graphics.BitmapFactory.decodeResource(getResources(), R.drawable.ic_art);
            if (ic != null) setTaskDescription(new android.app.ActivityManager.TaskDescription(isSpace() ? "Comatoze Space" : "Comatoze", ic, Color.parseColor("#101412")));
        } catch (Throwable ignore) { }
        rootView = new FrameLayout(this);
        rootView.setBackgroundColor(Color.parseColor("#101412"));
        setContentView(rootView);

        getWindow().setStatusBarColor(Color.parseColor("#080C0A"));
        getWindow().setNavigationBarColor(Color.parseColor("#080C0A"));
        if (isSpace()) { immersive(); watchInsets(); }
        // Tidak ada layar pemeriksaan terpisah: manager langsung terbuka dan onboarding di dalamnya
        // yang memeriksa root/modul. Game Space tidak meminta root sendiri (izin root milik aplikasi yang sama).
        startWeb();
        checkRoot();
    }

    /** Mode Game Space? Ya bila dibuka lewat SpaceActivity (ikon Comatoze Space); UI & kode dipakai bersama manager. */
    protected boolean isSpace() { return false; }

    /** Alamat halaman + parameter: space=1 (mode Game Space), lang/th/acc (sinkron dari manager), sub (buka sub-halaman manager). */
    private String webUrl() {
        StringBuilder u = new StringBuilder("https://" + HOST + "/index.html");
        String sep = "?";
        if (isSpace()) { u.append("?space=1"); sep = "&"; }
        Intent in = getIntent();
        if (in != null) {
            for (String k : new String[]{"lang", "th", "acc", "sub"}) {
                String v = in.getStringExtra(k);
                if (v != null && v.matches("[A-Za-z0-9_:.-]{1,40}")) { u.append(sep).append(k).append('=').append(v); sep = "&"; }
            }
        }
        return u.toString();
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        setIntent(i);
        if (wv != null && (i.hasExtra("sub") || i.hasExtra("lang"))) wv.loadUrl(webUrl());
    }

    /** Pastikan bebas optimasi baterai: root sudah mencoba (appperm); bila sistem masih membatasi, minta izin resmi (maks. 2 kali). */
    private void askBackground() {
        try {
            final android.os.PowerManager pm = (android.os.PowerManager) getSystemService(POWER_SERVICE);
            if (pm == null || pm.isIgnoringBatteryOptimizations(getPackageName())) return;
            final android.content.SharedPreferences sp = getSharedPreferences("cz", MODE_PRIVATE);
            final int n = sp.getInt("bg_asked", 0);
            if (n >= 2) return;
            sp.edit().putInt("bg_asked", n + 1).apply();
            ui.post(new Runnable() {
                @Override public void run() {
                    if (isFinishing()) return;
                    try {
                        startActivity(new Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS)
                                .setData(Uri.parse("package:" + getPackageName())));
                    } catch (Throwable e) {
                        try { startActivity(new Intent(android.provider.Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)); } catch (Throwable ignored) { }
                    }
                }
            });
        } catch (Throwable ignored) { }
    }

    /** Cek root + modul di latar (tanpa layar penghalang; status tampil di onboarding/manager). Tidak dipakai di Game Space. */
    private void checkRoot() {
        if (checking || isSpace()) return;
        checking = true;
        pool.execute(new Runnable() {
            @Override public void run() {
                final boolean root = Root.available();
                final boolean mod = root && Root.exec("test -f " + Root.MOD + "/webroot/index.html").code == 0;
                if (mod) {
                    Root.exec(Root.BIN + " appperm");
                    try { startForegroundService(new Intent(MainActivity.this, StatusService.class)); } catch (Throwable ignored) { }
                    askBackground();
                }
                ui.post(new Runnable() {
                    @Override public void run() {
                        checking = false;
                        getSharedPreferences("cz", MODE_PRIVATE).edit().putBoolean("rootok", mod).apply();
                    }
                });
            }
        });
    }

    private static final int REQ_PICK = 4107;
    private ValueCallback<Uri[]> fileCb;

    @Override
    protected void onActivityResult(int req, int res, Intent data) {
        if (req == REQ_PICK) {
            if (fileCb != null) {
                Uri[] r = null;
                if (res == RESULT_OK && data != null && data.getData() != null) r = new Uri[]{data.getData()};
                fileCb.onReceiveValue(r);
                fileCb = null;
            }
            return;
        }
        super.onActivityResult(req, res, data);
    }

    private int dp(int v) { return (int) (v * getResources().getDisplayMetrics().density + 0.5f); }

    private void startWeb() {
        wv = new WebView(this);
        WebSettings s = wv.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setSupportZoom(false);
        s.setTextZoom(100);
        s.setCacheMode(WebSettings.LOAD_NO_CACHE);
        wv.setBackgroundColor(Color.TRANSPARENT);
        wv.addJavascriptInterface(new Bridge(), "ksu");
        wv.setWebViewClient(new WebViewClient() {
            @Override
            public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
                return serve(r.getUrl());
            }
            @Override
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                Uri u = r.getUrl();
                if (HOST.equals(u.getHost())) return false;
                String sc = u.getScheme();
                if ("http".equals(sc) || "https".equals(sc) || "tg".equals(sc)) {
                    try { startActivity(new Intent(Intent.ACTION_VIEW, u)); } catch (Exception ignored) { }
                }
                return true;
            }
            @Override
            public void onPageFinished(WebView v, String url) {
                bars();
                if (isSpace()) pushInsets();
                ui.postDelayed(new Runnable() { @Override public void run() { bars(); } }, 700);
            }
        });
        // Pemilih gambar dari galeri (latar belakang kustom): <input type=file> di WebView butuh ini
        wv.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> cb, FileChooserParams p) {
                if (fileCb != null) { fileCb.onReceiveValue(null); fileCb = null; }
                fileCb = cb;
                try {
                    Intent i = new Intent(Intent.ACTION_GET_CONTENT);
                    i.addCategory(Intent.CATEGORY_OPENABLE);
                    String[] acc = p != null ? p.getAcceptTypes() : null;
                    java.util.ArrayList<String> mt = new java.util.ArrayList<String>();
                    if (acc != null) for (String t : acc) if (t != null && t.trim().length() > 0) mt.add(t.trim());
                    boolean vid = mt.size() > 0 && mt.get(0).startsWith("video");
                    if (mt.size() == 0) { i.setType("image/*"); }
                    else if (mt.size() == 1) { i.setType(mt.get(0)); }
                    else { i.setType("*/*"); i.putExtra(Intent.EXTRA_MIME_TYPES, mt.toArray(new String[0])); }
                    startActivityForResult(Intent.createChooser(i, vid ? "Pilih video" : "Pilih gambar"), REQ_PICK);
                } catch (Exception e) { fileCb = null; return false; }
                return true;
            }
        });
        rootView.addView(wv, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        wv.loadUrl(webUrl());
    }

    /** Space: layar benar-benar penuh (status bar + nav bar disembunyikan, konten sampai ke area kamera/cutout). */
    private void immersive() {
        if (!isSpace()) return;
        try {
            Window w = getWindow();
            if (Build.VERSION.SDK_INT >= 28) {
                WindowManager.LayoutParams lp = w.getAttributes();
                lp.layoutInDisplayCutoutMode = Build.VERSION.SDK_INT >= 30
                        ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                        : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                w.setAttributes(lp);
            }
            w.setStatusBarColor(Color.TRANSPARENT);
            w.setNavigationBarColor(Color.TRANSPARENT);
            if (Build.VERSION.SDK_INT >= 30) {
                w.setDecorFitsSystemWindows(false);
                android.view.WindowInsetsController c = w.getInsetsController();
                if (c != null) {
                    c.hide(WindowInsets.Type.systemBars());
                    c.setSystemBarsBehavior(android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                }
            } else {
                w.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
            }
        } catch (Throwable ignored) { }
    }

    /** Inset aman (px) dari area kamera/cutout; dikirim ke halaman supaya isi tidak tertutup lubang kamera. */
    private volatile int insL, insT, insR, insB;

    private String insetsCss() {
        float d = getResources().getDisplayMetrics().density;
        if (d <= 0) d = 1f;
        return Math.round(insL / d) + "," + Math.round(insT / d) + "," + Math.round(insR / d) + "," + Math.round(insB / d);
    }

    private void pushInsets() {
        if (wv != null) wv.evaluateJavascript("window.czIns&&czIns(" + insetsCss() + ")", null);
    }

    private void watchInsets() {
        try {
            rootView.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override public WindowInsets onApplyWindowInsets(View v, WindowInsets in) {
                    try {
                        int l = 0, t = 0, r = 0, b = 0;
                        if (Build.VERSION.SDK_INT >= 28 && in.getDisplayCutout() != null) {
                            l = in.getDisplayCutout().getSafeInsetLeft(); t = in.getDisplayCutout().getSafeInsetTop();
                            r = in.getDisplayCutout().getSafeInsetRight(); b = in.getDisplayCutout().getSafeInsetBottom();
                        }
                        if (l != insL || t != insT || r != insR || b != insB) {
                            insL = l; insT = t; insR = r; insB = b;
                            pushInsets();
                        }
                    } catch (Throwable ignored) { }
                    return in;
                }
            });
            rootView.requestApplyInsets();
        } catch (Throwable ignored) { }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && isSpace()) immersive();
    }

    /** Warna status bar / nav bar mengikuti latar halaman (terang/gelap). */
    private void bars() {
        if (isSpace()) { immersive(); return; }
        if (wv == null) return;
        wv.evaluateJavascript("getComputedStyle(document.documentElement).backgroundColor", new android.webkit.ValueCallback<String>() {
            @Override public void onReceiveValue(String v) {
                if (v == null) return;
                Matcher m = Pattern.compile("(\\d+)\\D+(\\d+)\\D+(\\d+)").matcher(v);
                if (!m.find()) return;
                int r = Integer.parseInt(m.group(1)), g = Integer.parseInt(m.group(2)), bl = Integer.parseInt(m.group(3));
                int c = Color.rgb(r, g, bl);
                boolean light = (0.299 * r + 0.587 * g + 0.114 * bl) > 150;
                getWindow().setStatusBarColor(c);
                getWindow().setNavigationBarColor(c);
                int f = getWindow().getDecorView().getSystemUiVisibility();
                if (light) f |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                else f &= ~(View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);
                getWindow().getDecorView().setSystemUiVisibility(f);
            }
        });
    }

    private WebResourceResponse notFound() {
        return new WebResourceResponse("text/plain", "utf-8", 404, "Not Found", new HashMap<String, String>(), new ByteArrayInputStream(new byte[0]));
    }

    private WebResourceResponse serve(Uri u) {
        try {
            String sc = u.getScheme();
            if ("ksu".equals(sc) && "icon".equals(u.getHost())) {
                String pkg = u.getLastPathSegment();
                if (pkg == null || !pkg.matches("[A-Za-z0-9_.]+")) return notFound();
                byte[] png = icon(pkg);
                if (png == null) return notFound();
                return new WebResourceResponse("image/png", null, new ByteArrayInputStream(png));
            }
            if ("https".equals(sc) && HOST.equals(u.getHost())) {
                String p = u.getPath();
                if (p == null || p.equals("/") || p.isEmpty()) p = "/index.html";
                if (p.contains("..") || !p.matches("/[A-Za-z0-9_./-]+")) return notFound();
                Root.Res r = Root.exec("cat " + Root.MOD + "/webroot" + p);
                if (r.code == 0 && r.raw.length > 0) return new WebResourceResponse(mime(p), "utf-8", new ByteArrayInputStream(r.raw));
                // Root belum diberikan / modul belum terpasang: pakai salinan UI yang ikut di dalam APK
                try {
                    java.io.InputStream in = getAssets().open(p.substring(1));
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    byte[] buf = new byte[16384];
                    int n;
                    while ((n = in.read(buf)) > 0) bo.write(buf, 0, n);
                    in.close();
                    return new WebResourceResponse(mime(p), "utf-8", new ByteArrayInputStream(bo.toByteArray()));
                } catch (Exception e2) { return notFound(); }
            }
        } catch (Exception ignored) { }
        return null;
    }

    private static String mime(String p) {
        String l = p.toLowerCase();
        if (l.endsWith(".html")) return "text/html";
        if (l.endsWith(".js")) return "application/javascript";
        if (l.endsWith(".css")) return "text/css";
        if (l.endsWith(".png")) return "image/png";
        if (l.endsWith(".jpg") || l.endsWith(".jpeg")) return "image/jpeg";
        if (l.endsWith(".svg")) return "image/svg+xml";
        if (l.endsWith(".json")) return "application/json";
        return "application/octet-stream";
    }

    private byte[] icon(String pkg) {
        try {
            Drawable d = getPackageManager().getApplicationIcon(pkg);
            int sz = 96;
            Bitmap bm = Bitmap.createBitmap(sz, sz, Bitmap.Config.ARGB_8888);
            Canvas c = new Canvas(bm);
            d.setBounds(0, 0, sz, sz);
            d.draw(c);
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            bm.compress(Bitmap.CompressFormat.PNG, 100, bo);
            return bo.toByteArray();
        } catch (Exception e) {
            return null;
        }
    }

    /** Jembatan kompatibel KernelSU WebUI: ksu.exec(cmd, optsJson, callbackName) + ksu.getPackagesInfo(json). */
    private final class Bridge {
        @JavascriptInterface
        public void exec(final String cmd, String opts, final String cb) {
            if (cb == null || !cb.matches("[A-Za-z0-9_]+")) return;
            pool.execute(new Runnable() {
                @Override public void run() {
                    Root.Res r = Root.exec(cmd);
                    final String js = cb + "(" + r.code + "," + JSONObject.quote(r.out()) + "," + JSONObject.quote(r.err) + ")";
                    ui.post(new Runnable() { @Override public void run() { if (wv != null) wv.evaluateJavascript(js, null); } });
                }
            });
        }

        @JavascriptInterface
        public String getPackagesInfo(String json) {
            JSONArray out = new JSONArray();
            try {
                JSONArray in = new JSONArray(json);
                PackageManager pm = getPackageManager();
                for (int i = 0; i < in.length(); i++) {
                    String p = in.getString(i);
                    try {
                        ApplicationInfo ai = pm.getApplicationInfo(p, 0);
                        JSONObject o = new JSONObject();
                        o.put("packageName", p);
                        o.put("appLabel", String.valueOf(pm.getApplicationLabel(ai)));
                        out.put(o);
                    } catch (Exception ignored) { }
                }
            } catch (Exception ignored) { }
            return out.toString();
        }

        /** Panel geser game: 1 = aktif dan izin overlay ada, 0 = mati, -1 = saklar hidup tetapi izin belum diberikan. */
        @JavascriptInterface
        public int spState() {
            if (!SwipePanel.enabled(MainActivity.this)) return 0;
            return SwipePanel.canDraw(MainActivity.this) ? 1 : -1;
        }

        @JavascriptInterface
        public int spSide() { return SwipePanel.side(MainActivity.this); }

        @JavascriptInterface
        public void spSetSide(int s) { SwipePanel.setSide(MainActivity.this, s); }

        /** Gagang geser: JSON {"side","len","sens"} (len/sens 0..100, 50 = bawaan). */
        @JavascriptInterface
        public String spEdge() { return SwipePanel.edgeJson(MainActivity.this); }

        @JavascriptInterface
        public void spSetEdge(int side, int len, int sens) { SwipePanel.setEdge(MainActivity.this, side, len, sens); }

        /** Pilihan warna panel: "auto" (ikut manager) atau nama warna manager. */
        @JavascriptInterface
        public String spAcc() { return SwipePanel.accChoice(MainActivity.this); }

        @JavascriptInterface
        public void spSetAcc(String a) { SwipePanel.setAccChoice(MainActivity.this, a); }

        /** Dipanggil UI manager tiap warna aksen manager berubah. */
        @JavascriptInterface
        public String spLang() { return Lang.en(MainActivity.this) ? "en" : "id"; }

        @JavascriptInterface
        public void spSetLang(String l) { Lang.set(MainActivity.this, l); SwipePanel.langChanged(MainActivity.this); }

        @JavascriptInterface
        public void spMgrAcc(String a) { SwipePanel.setMgrAcc(MainActivity.this, a); }

        @JavascriptInterface
        public boolean spSet(final boolean on) {
            if (!on) { SwipePanel.setEnabled(MainActivity.this, false); spWant = false; return true; }
            if (SwipePanel.canDraw(MainActivity.this)) { SwipePanel.setEnabled(MainActivity.this, true); return true; }
            spWant = true;   // minta izin "tampil di atas aplikasi lain"; saklar menyala setelah izin diberikan (lihat onResume)
            ui.post(new Runnable() {
                @Override public void run() {
                    try {
                        startActivity(new android.content.Intent(android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                                android.net.Uri.parse("package:" + getPackageName())));
                    } catch (Throwable ignored) {   // layar izin tidak bisa dibuka: coba beri izin lewat root
                        spWant = false;
                        pool.execute(new Runnable() { @Override public void run() {
                            Root.exec("appops set " + getPackageName() + " SYSTEM_ALERT_WINDOW allow");
                            ui.post(new Runnable() { @Override public void run() {
                                if (SwipePanel.canDraw(MainActivity.this)) SwipePanel.setEnabled(MainActivity.this, true);
                                if (wv != null) wv.evaluateJavascript("window.spChanged&&window.spChanged()", null);
                            } });
                        } });
                    }
                }
            });
            return false;
        }

        @JavascriptInterface
        public void toast(final String t) {
            ui.post(new Runnable() { @Override public void run() { Toast.makeText(MainActivity.this, t, Toast.LENGTH_SHORT).show(); } });
        }

        @JavascriptInterface
        public boolean isSpace() { return MainActivity.this.isSpace(); }

        /** Inset aman cutout dalam px CSS: "kiri,atas,kanan,bawah". */
        @JavascriptInterface
        public String insets() { return insetsCss(); }

        /** Tampilkan/sembunyikan ikon peluncur APK ini (alias Launcher) tanpa menutup aplikasi. Hanya untuk paket sendiri. */
        @JavascriptInterface
        public boolean setLauncher(boolean on) {
            try {
                getPackageManager().setComponentEnabledSetting(new android.content.ComponentName(MainActivity.this, "com.comatoze.Launcher"),
                    on ? android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED : android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    android.content.pm.PackageManager.DONT_KILL_APP);
                return true;
            } catch (Throwable t) { return false; }
        }

        /** Apakah ikon peluncur APK ini sedang tampil? */
        /**
         * Mulai game secepat mungkin: persiapan root (biner Rust langsung, dibatasi 2 dtk) lalu dibuka lewat startActivity,
         * tanpa skrip shell dan tanpa `am start`. false = game tidak punya activity peluncur (JS memakai jalur root).
         */
        @JavascriptInterface
        public boolean launchGame(final String pkg) {
            if (pkg == null || !pkg.matches("[A-Za-z0-9._]+")) return false;
            final Intent i = getPackageManager().getLaunchIntentForPackage(pkg);
            if (i == null) return false;
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            pool.execute(new Runnable() {
                @Override public void run() {
                    Root.exec(Root.RS + " up gameprep " + pkg + " >/dev/null 2>&1", 2);
                    ui.post(new Runnable() { @Override public void run() {
                        try { startActivity(i); } catch (Throwable ignored) { }
                    } });
                }
            });
            return true;
        }

        /** Versi modul yang aktif, dibaca dari properti sistem yang dipasang modul saat boot. Tidak butuh root; "" = tidak ada. */
        @JavascriptInterface
        public String moduleVer() {
            try {
                Process p = Runtime.getRuntime().exec(new String[]{"getprop", "debug.comatoze.module"});
                try (java.io.BufferedReader r = new java.io.BufferedReader(new java.io.InputStreamReader(p.getInputStream()))) {
                    String v = r.readLine();
                    return v == null ? "" : v.trim();
                } finally { p.destroy(); }
            } catch (Throwable t) { return ""; }
        }

        /** Ikon peluncur Comatoze Space (alias SpaceLauncher) tampil? */
        @JavascriptInterface
        public boolean spaceLauncherOn() {
            try {
                return getPackageManager().getComponentEnabledSetting(new android.content.ComponentName(MainActivity.this, "com.comatoze.SpaceLauncher"))
                        != android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED;
            } catch (Throwable t) { return true; }
        }

        /** Tampilkan/sembunyikan ikon Comatoze Space di layar utama (tanpa root). Mengembalikan kondisi akhir. */
        @JavascriptInterface
        public boolean setSpaceLauncher(boolean on) {
            try {
                getPackageManager().setComponentEnabledSetting(new android.content.ComponentName(MainActivity.this, "com.comatoze.SpaceLauncher"),
                        on ? android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED : android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                        android.content.pm.PackageManager.DONT_KILL_APP);
            } catch (Throwable t) { }
            return spaceLauncherOn();
        }

        @JavascriptInterface
        public boolean launcherOn() {
            try {
                int st = getPackageManager().getComponentEnabledSetting(new android.content.ComponentName(MainActivity.this, "com.comatoze.Launcher"));
                return st != android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED;
            } catch (Throwable t) { return true; }
        }

        /** Manager: buka APK Comatoze Space (bila terpasang), sambil mengirim bahasa/tema/aksen. false = belum terpasang. */
        @JavascriptInterface
        public boolean openSpace(String lang, String th, String acc) {
            try {
                Intent i = new Intent(MainActivity.this, SpaceActivity.class);   // eksplisit: tetap jalan walau ikon peluncur Space disembunyikan
                i.putExtra("lang", lang).putExtra("th", th).putExtra("acc", acc);
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
                startActivity(i);
                return true;
            } catch (Throwable t) { return false; }
        }

        /** Space: buka manager (opsional langsung ke sub-halaman). */
        @JavascriptInterface
        public boolean openManager(String sub) {
            try {
                Intent i = new Intent(MainActivity.this, MainActivity.class);
                if (sub != null && sub.length() > 0) i.putExtra("sub", sub);
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
                startActivity(i);
                return true;
            } catch (Throwable t) { return false; }
        }

        @JavascriptInterface
        public void closeApp() {
            ui.post(new Runnable() { @Override public void run() { finish(); } });
        }

        @JavascriptInterface
        public void fullScreen(final boolean on) {
            ui.post(new Runnable() {
                @Override public void run() {
                    try {
                        setRequestedOrientation(on ? android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                                                   : android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
                        View d = getWindow().getDecorView();
                        if (on) {
                            d.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                                    | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
                        } else {
                            d.setSystemUiVisibility(View.SYSTEM_UI_FLAG_VISIBLE);
                            bars();
                        }
                    } catch (Throwable ignored) { }
                }
            });
        }

    }

    private volatile boolean spWant;

    @Override
    protected void onResume() {
        super.onResume();
        if (wv != null) wv.evaluateJavascript("window.czResume&&czResume()", null); // baru kembali dari KernelSU: cek ulang
        if (wv != null && !isSpace() && !getSharedPreferences("cz", MODE_PRIVATE).getBoolean("rootok", false)) checkRoot(); // root baru diberikan lewat onboarding
        if (spWant) {
            spWant = false;
            if (SwipePanel.canDraw(this)) SwipePanel.setEnabled(this, true);
            if (wv != null) wv.evaluateJavascript("window.spChanged&&window.spChanged()", null);
        }
    }

    @Override
    public void onBackPressed() {
        if (wv != null && wv.canGoBack()) wv.goBack();
        else super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        pool.shutdown();
        if (wv != null) { wv.destroy(); wv = null; }
        super.onDestroy();
    }
}
