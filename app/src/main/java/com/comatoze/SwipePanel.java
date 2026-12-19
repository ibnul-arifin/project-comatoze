package com.comatoze;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.content.SharedPreferences;
import android.graphics.Typeface;
import android.graphics.Rect;
import android.graphics.RectF;
import android.media.AudioManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

import org.json.JSONObject;

import java.util.Collections;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.regex.Pattern;

/**
 * Panel geser dalam game (Smart Panel Comatoze) + overlay crosshair.
 * Selama game terdaftar ada di depan, gagang tipis muncul di tepi layar (kiri/kanan). Geser ke dalam (atau ketuk)
 * -> panel (assets/swipepanel.html) muncul. Crosshair digambar di jendela terpisah yang tidak menerima sentuhan.
 * Perintah panel lewat skrip modul (Root.BIN) dan dibatasi daftar perintah yang diizinkan.
 */
public final class SwipePanel {
    private static final String PREF = "swipepanel";
    private static SwipePanel inst;

    public static synchronized SwipePanel get(Context c) {
        if (inst == null) inst = new SwipePanel(c.getApplicationContext());
        return inst;
    }

    public static boolean enabled(Context c) { return c.getSharedPreferences(PREF, 0).getBoolean("on", false); }
    public static void setEnabled(Context c, boolean on) {
        c.getSharedPreferences(PREF, 0).edit().putBoolean("on", on).apply();
        get(c).refresh();
    }
    /** 0 = kiri, 1 = kanan. */
    public static int side(Context c) { return c.getSharedPreferences(PREF, 0).getInt("side", 0); }
    public static void setSide(Context c, int s) {
        c.getSharedPreferences(PREF, 0).edit().putInt("side", s == 1 ? 1 : 0).apply();
        get(c).refresh();
    }
    public static boolean canDraw(Context c) { return Build.VERSION.SDK_INT < 23 || Settings.canDrawOverlays(c); }

    private static final String[] ACCS = {"lavender", "mawar", "ungu", "biru", "jingga", "hijau"};
    private static String okAcc(String a) {
        if (a != null) for (String s : ACCS) if (s.equals(a)) return a;
        return null;
    }
    /** Pilihan pengguna: "auto" (ikut manager) atau salah satu warna manager. */
    public static String accChoice(Context c) {
        String a = okAcc(c.getSharedPreferences(PREF, 0).getString("acc", "auto"));
        return a == null ? "auto" : a;
    }
    public static void setAccChoice(Context c, String a) {
        String v = okAcc(a);
        c.getSharedPreferences(PREF, 0).edit().putString("acc", v == null ? "auto" : v).apply();
    }
    /** Warna aksen manager saat ini (didorong dari UI manager). */
    public static void setMgrAcc(Context c, String a) {
        String v = okAcc(a);
        if (v != null) c.getSharedPreferences(PREF, 0).edit().putString("macc", v).apply();
    }
    public static String accResolved(Context c) {
        String ch = accChoice(c);
        if (!"auto".equals(ch)) return ch;
        String m = okAcc(c.getSharedPreferences(PREF, 0).getString("macc", "lavender"));
        return m == null ? "lavender" : m;
    }

    private final Context ctx;
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final ExecutorService cmdPool = Executors.newFixedThreadPool(2);
    private WindowManager wm;
    private volatile boolean inGame;
    private volatile String pkg = "";
    private volatile String lastSt = "";
    private EdgeView edge;
    private CrossView cross;
    private WebView panel;
    private int edgeSide = -1;

    private SwipePanel(Context c) { ctx = c; }

    private WindowManager wm() {
        if (wm == null) wm = (WindowManager) ctx.getSystemService(Context.WINDOW_SERVICE);
        return wm;
    }

    private int dp(int v) { return Math.round(v * ctx.getResources().getDisplayMetrics().density); }

    private static int overlayType() {
        return Build.VERSION.SDK_INT >= 26 ? WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
                : WindowManager.LayoutParams.TYPE_PHONE;
    }

    // ---------------------------------------------------------------- status dari StatusService
    /** line = baris "ST|..." lengkap; dipakai juga untuk mengisi meter panel tanpa membuka proses root baru. */
    public void onStatus(boolean game, String p, String line) {
        final boolean g = game;
        final String pk = p == null ? "" : p;
        lastSt = line == null ? "" : line;
        ui.post(new Runnable() {
            @Override public void run() {
                inGame = g;
                FpsChip ch0 = chip; if (ch0 != null) ch0.setSt(lastSt);
                if (g && pk.length() > 0) pkg = pk;
                update();
                WebView w = panel;
                if (w != null && lastSt.length() > 0) w.evaluateJavascript("window.SP_ST&&window.SP_ST(" + JSONObject.quote(lastSt) + ")", null);
            }
        });
    }

    public void refresh() { ui.post(new Runnable() { @Override public void run() { update(); } }); }

    public void shutdown() {
        ui.post(new Runnable() { @Override public void run() { closePanel(); hideEdge(); hideCross(); hideChip(); destroyWarm(); stopFast(); sh.close(); shMode.close(); } });
    }

    private boolean want() { return enabled(ctx) && canDraw(ctx) && inGame; }

    private void update() {
        if (want()) {
            int s = side(ctx);
            if (edge != null && edgeSide != s) hideEdge();
            if (edge == null && panel == null) showEdge();
            preload();
            updateCross();
            updateChip();
            syncFast();
        } else {
            closePanel();
            hideEdge();
            hideCross();
            hideChip();
            destroyWarm();
            stopFast();
        }
    }

    // ---------------------------------------------------------------- gagang tepi
    private final class EdgeView extends View {
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF r = new RectF();
        private final boolean right;
        EdgeView(Context c, boolean right) { super(c); this.right = right; }
        @Override protected void onDraw(Canvas c) {
            int w = getWidth(), h = getHeight();
            float pw = dp(4), ph = Math.min(h, dp(72));
            float x = right ? w - pw - dp(2) : dp(2);
            r.set(x, (h - ph) / 2f, x + pw, (h + ph) / 2f);
            p.setColor(0x66FFFFFF);
            c.drawRoundRect(r, pw / 2f, pw / 2f, p);
        }
        @Override protected void onLayout(boolean changed, int l, int t, int rr, int b) {
            super.onLayout(changed, l, t, rr, b);
            if (Build.VERSION.SDK_INT >= 29) {
                try { setSystemGestureExclusionRects(Collections.singletonList(new Rect(0, 0, rr - l, b - t))); } catch (Throwable ignored) { }
            }
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    private void showEdge() {
        try {
            final boolean right = side(ctx) == 1;
            final EdgeView v = new EdgeView(ctx, right);
            final WindowManager.LayoutParams lp = new WindowManager.LayoutParams(dp(18), dp(220), overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                            | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    PixelFormat.TRANSLUCENT);
            lp.gravity = Gravity.CENTER_VERTICAL | (right ? Gravity.END : Gravity.START);
            final int need = dp(18);
            v.setOnTouchListener(new View.OnTouchListener() {
                float dx, dy; boolean fired;
                @Override public boolean onTouch(View view, MotionEvent e) {
                    switch (e.getActionMasked()) {
                        case MotionEvent.ACTION_DOWN: dx = e.getRawX(); dy = e.getRawY(); fired = false; return true;
                        case MotionEvent.ACTION_MOVE: {
                            if (fired) return true;
                            float mx = e.getRawX() - dx;
                            float inward = right ? -mx : mx;
                            if (inward > need && Math.abs(e.getRawY() - dy) < inward * 1.5f) { fired = true; openPanel(); }
                            return true;
                        }
                        case MotionEvent.ACTION_UP:
                            if (!fired && Math.hypot(e.getRawX() - dx, e.getRawY() - dy) < dp(6)) openPanel();   // ketuk gagang = buka juga
                            return true;
                        default: return true;
                    }
                }
            });
            wm().addView(v, lp);
            edge = v;
            edgeSide = right ? 1 : 0;
        } catch (Throwable t) { edge = null; edgeSide = -1; }
    }

    private void hideEdge() {
        if (edge == null) return;
        try { wm().removeView(edge); } catch (Throwable ignored) { }
        edge = null;
        edgeSide = -1;
    }

    // ---------------------------------------------------------------- crosshair (jendela terpisah, tidak menerima sentuhan)
    private final class CrossView extends View {
        final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        final Path path = new Path();
        String id = "plus"; float size = 28, alpha = .95f, ox = 0, oy = 0; int color = 0xFF39E5C6;
        CrossView(Context c) { super(c); }
        void set(JSONObject o) {
            id = o.optString("id", "plus");
            size = (float) o.optDouble("s", 28);
            alpha = Math.max(.15f, Math.min(1f, (float) o.optDouble("a", 95) / 100f));
            ox = (float) o.optDouble("x", 0);
            oy = (float) o.optDouble("y", 0);
            try { color = Color.parseColor(o.optString("c", "#39e5c6")); } catch (Throwable t) { color = 0xFF39E5C6; }
            invalidate();
        }
        @Override protected void onDraw(Canvas c) {
            float d = getResources().getDisplayMetrics().density;
            float s = Math.max(14f, size), half = s / 2f, sw = Math.max(1.6f, s * 0.08f);
            c.save();
            c.translate(getWidth() / 2f + ox * d, getHeight() / 2f + oy * d);
            c.translate(-half * d, -half * d);
            c.scale(d, d);
            p.setColor(color);
            p.setAlpha(Math.round(alpha * 255));
            p.setStrokeCap(Paint.Cap.ROUND);
            p.setStyle(Paint.Style.STROKE);
            p.setStrokeWidth(sw);
            if ("dot".equals(id)) {
                p.setStyle(Paint.Style.FILL);
                c.drawCircle(half, half, Math.max(2.4f, s * 0.13f), p);
            } else if ("circle".equals(id)) {
                c.drawCircle(half, half, half * 0.62f, p);
                p.setStyle(Paint.Style.FILL);
                c.drawCircle(half, half, Math.max(1.5f, s * 0.06f), p);
            } else if ("cross".equals(id)) {
                c.drawLine(half * 0.35f, half * 0.35f, s - half * 0.35f, s - half * 0.35f, p);
                c.drawLine(s - half * 0.35f, half * 0.35f, half * 0.35f, s - half * 0.35f, p);
            } else if ("tshape".equals(id)) {
                c.drawLine(half * 0.25f, half * 0.55f, s - half * 0.25f, half * 0.55f, p);
                c.drawLine(half, half * 0.55f, half, s - half * 0.2f, p);
            } else if ("diamond".equals(id)) {
                path.reset();
                path.moveTo(half, half * 0.25f); path.lineTo(s - half * 0.25f, half);
                path.lineTo(half, s - half * 0.25f); path.lineTo(half * 0.25f, half); path.close();
                c.drawPath(path, p);
            } else if ("sniper".equals(id)) {
                p.setStrokeWidth(sw * 0.85f);
                c.drawCircle(half, half, half * 0.68f, p);
                p.setStrokeWidth(sw * 0.75f);
                p.setStrokeCap(Paint.Cap.BUTT);
                c.drawLine(0, half, s, half, p);
                c.drawLine(half, 0, half, s, p);
            } else {   // plus
                c.drawLine(half, half * 0.2f, half, half * 0.75f, p);
                c.drawLine(half, s - half * 0.75f, half, s - half * 0.2f, p);
                c.drawLine(half * 0.2f, half, half * 0.75f, half, p);
                c.drawLine(s - half * 0.75f, half, s - half * 0.2f, half, p);
            }
            c.restore();
        }
    }

    private JSONObject xhCfg() {
        try { return new JSONObject(ctx.getSharedPreferences(PREF, 0).getString("xh", "{}")); } catch (Throwable t) { return new JSONObject(); }
    }

    private void updateCross() {
        JSONObject o = xhCfg();
        if (!want() || !o.optBoolean("on", false)) { hideCross(); return; }
        try {
            if (cross == null) {
                CrossView v = new CrossView(ctx);
                WindowManager.LayoutParams lp = new WindowManager.LayoutParams(WindowManager.LayoutParams.MATCH_PARENT,
                        WindowManager.LayoutParams.MATCH_PARENT, overlayType(),
                        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                        PixelFormat.TRANSLUCENT);
                lp.gravity = Gravity.TOP | Gravity.START;
                if (Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                wm().addView(v, lp);
                cross = v;
            }
            cross.set(o);
        } catch (Throwable t) { cross = null; }
    }

    private void hideCross() {
        if (cross == null) return;
        try { wm().removeView(cross); } catch (Throwable ignored) { }
        cross = null;
    }

    // ---------------------------------------------------------------- panel
    // WebView dibuat dan dimuat SEBELUM digeser (begitu game terdeteksi), jadi saat gagang digeser panel tinggal dipasang.
    // Jendela panel hanya seukuran panel (bukan layar penuh); tap di luar ditangkap View kosong yang tidak menggambar apa pun.
    private WebView warm;
    private boolean warmLoaded;
    private boolean pendingOpen;
    private volatile String statusCache = "";
    private final Root.Shell sh = new Root.Shell();     // fitur & lain-lain
    private final Root.Shell shMode = new Root.Shell(); // mode/refresh: lambat, jangan menahan antrean fitur
    private int fastGen;
    private Process fast;

    @SuppressLint({"SetJavaScriptEnabled", "ClickableViewAccessibility"})
    private void preload() {
        if (warm != null || !want()) return;
        try {
            final WebView w = new WebView(ctx);
            WebSettings s = w.getSettings();
            s.setJavaScriptEnabled(true);
            s.setDomStorageEnabled(false);
            s.setAllowFileAccess(true);
            s.setAllowContentAccess(false);
            s.setAllowFileAccessFromFileURLs(false);
            s.setAllowUniversalAccessFromFileURLs(false);
            s.setCacheMode(WebSettings.LOAD_DEFAULT);
            w.setBackgroundColor(0);
            w.setOverScrollMode(View.OVER_SCROLL_NEVER);
            w.setVerticalScrollBarEnabled(false);
            w.setHorizontalScrollBarEnabled(false);
            w.addJavascriptInterface(new Bridge(), "SPB");
            w.setOnKeyListener(new View.OnKeyListener() {
                @Override public boolean onKey(View v, int code, KeyEvent e) {
                    if (code == KeyEvent.KEYCODE_BACK && e.getAction() == KeyEvent.ACTION_UP) { closePanel(); update(); return true; }
                    return code == KeyEvent.KEYCODE_BACK;
                }
            });
            w.setWebViewClient(new WebViewClient() {
                @Override public void onPageFinished(WebView v, String url) {
                    warmLoaded = true;
                    if (pendingOpen) { pendingOpen = false; openPanel(); }
                }
            });
            // Jendela dipasang SEKALI, tersembunyi + tidak menerima sentuhan; membuka panel = tampilkan saja (tanpa membuat jendela baru).
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(WindowManager.LayoutParams.MATCH_PARENT,
                    WindowManager.LayoutParams.MATCH_PARENT, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                            | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                            | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
                    PixelFormat.TRANSLUCENT);
            lp.softInputMode = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING;
            w.setVisibility(View.INVISIBLE);
            wm().addView(w, lp);
            warm = w;
            warmLoaded = false;
            w.loadUrl("file:///android_asset/swipepanel.html");
            refreshStatus();
        } catch (Throwable e) { warm = null; }
    }

    private void destroyWarm() {
        pendingOpen = false;
        if (warm == null) return;
        WebView w = warm;
        warm = null;
        panel = null;
        warmLoaded = false;
        try { wm().removeView(w); } catch (Throwable ignored) { }
        try { w.removeJavascriptInterface("SPB"); w.destroy(); } catch (Throwable ignored) { }
    }

    /** Ambil `status` penuh di latar (butuh beberapa detik); hasilnya dikirim ke panel kapan pun sudah siap. */
    private void refreshStatus() {
        cmdPool.execute(new Runnable() {
            @Override public void run() {
                try {
                    final long t0 = System.currentTimeMillis();
                    final String st = Root.exec(Root.BIN + " pstatus", 15).out();
                    if (st.length() == 0) return;
                    statusCache = st;
                    ui.post(new Runnable() { @Override public void run() {
                        WebView w = panel;
                        if (w != null) w.evaluateJavascript("window.SP_STATUS&&window.SP_STATUS(" + JSONObject.quote(statusCache) + "," + t0 + ")", null);
                    } });
                } catch (Throwable ignored) { }
            }
        });
    }

    private void setTouchable(View v, boolean on) {
        try {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) v.getLayoutParams();
            if (on) lp.flags &= ~WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE; else lp.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            wm().updateViewLayout(v, lp);
        } catch (Throwable ignored) { }
    }

    private void openPanel() {
        if (panel != null || !want()) return;
        if (warm == null) { pendingOpen = true; preload(); return; }
        if (!warmLoaded) { pendingOpen = true; return; }
        try {
            hideEdge();
            setTouchable(warm, true);       // layar penuh transparan: tap di luar kartu ditangani JS (closeP)
            warm.setVisibility(View.VISIBLE);
            panel = warm;
            sendInit(warm);
            syncFast();
            refreshStatus();
        } catch (Throwable e) { closePanel(); update(); }
    }

    private void sendInit(WebView v) {
        try {
            JSONObject o = new JSONObject();
            o.put("status", statusCache);
            o.put("st", lastSt);
            o.put("side", side(ctx));
            o.put("fg", pkg);
            o.put("label", label(pkg));
            o.put("acc", accResolved(ctx));
            o.put("xh", xhCfg());
            o.put("fov", fovJson());
            try { o.put("bright", Settings.System.getInt(ctx.getContentResolver(), Settings.System.SCREEN_BRIGHTNESS)); } catch (Throwable ignored) { }
            try {
                AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
                int mx = Math.max(1, am.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
                o.put("vol", Math.round(100f * am.getStreamVolume(AudioManager.STREAM_MUSIC) / mx));
            } catch (Throwable ignored) { }
            v.evaluateJavascript("window.SP_INIT&&window.SP_INIT(" + o.toString() + ")", null);
        } catch (Throwable ignored) { }
    }

    private String label(String p) {
        try {
            android.content.pm.PackageManager pm = ctx.getPackageManager();
            return String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(p, 0)));
        } catch (Throwable t) { return p; }
    }

    private void closePanel() {
        pendingOpen = false;
        if (panel == null) return;
        WebView w = panel;
        panel = null;
        try {
            w.evaluateJavascript("window.SP_HIDE&&window.SP_HIDE()", null);
            w.setVisibility(View.INVISIBLE);   // WebView tetap terpasang & hangat; hanya disembunyikan
            setTouchable(w, false);
        } catch (Throwable ignored) { }
        syncFast();
    }

    // ---------------------------------------------------------------- overlay FPS (chip di layar, tidak menerima sentuhan)
    public static boolean fovOn(Context c) { return c.getSharedPreferences(PREF, 0).getBoolean("fov_on", false); }
    private int fovInt(String k, int def, int max) {
        int v = ctx.getSharedPreferences(PREF, 0).getInt(k, def);
        return v < 0 || v > max ? def : v;
    }
    private String fovJson() {
        try {
            JSONObject o = new JSONObject();
            o.put("on", fovOn(ctx)); o.put("style", fovInt("fov_style", 0, 1)); o.put("size", fovInt("fov_size", 1, 2));
            o.put("mask", fovMask()); o.put("lock", ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false));
            return o.toString();
        } catch (Throwable t) { return "{}"; }
    }
    private int fovMask() { int m = fovInt("fov_mask", 1, 31); return m < 1 ? 1 : m; }
    private FpsChip chip;

    private void hideChip() {
        if (chip == null) return;
        try { wm().removeView(chip); } catch (Throwable ignored) { }
        chip = null;
    }

    private int[] screenSize() {
        android.util.DisplayMetrics dm = new android.util.DisplayMetrics();
        wm().getDefaultDisplay().getRealMetrics(dm);
        return new int[]{dm.widthPixels, dm.heightPixels};
    }

    private void updateChip() {
        if (!want() || !fovOn(ctx)) { hideChip(); return; }
        try {
            boolean add = chip == null;
            if (add) chip = new FpsChip(ctx);
            chip.cfg(fovInt("fov_style", 0, 1), fovInt("fov_size", 1, 2), fovMask(), accResolved(ctx));
            boolean lock = ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false);
            int flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                    | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                    | (lock ? WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE : 0);
            WindowManager.LayoutParams lp = add ? new WindowManager.LayoutParams(WindowManager.LayoutParams.WRAP_CONTENT,
                    WindowManager.LayoutParams.WRAP_CONTENT, overlayType(), flags, PixelFormat.TRANSLUCENT)
                    : (WindowManager.LayoutParams) chip.getLayoutParams();
            lp.flags = flags;
            lp.gravity = Gravity.TOP | Gravity.START;
            if (android.os.Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            chip.place(lp);
            if (add) wm().addView(chip, lp); else wm().updateViewLayout(chip, lp);
        } catch (Throwable t) { chip = null; }
    }

    private static int accColor(String a) {
        if ("mawar".equals(a)) return Color.rgb(244, 182, 204);
        if ("ungu".equals(a)) return Color.rgb(201, 184, 255);
        if ("biru".equals(a)) return Color.rgb(141, 180, 255);
        if ("jingga".equals(a)) return Color.rgb(255, 183, 124);
        if ("hijau".equals(a)) return Color.rgb(155, 214, 160);
        return Color.rgb(166, 183, 255);
    }

    /**
     * Chip FPS. Gaya 0 = kotak 3D hitam menonjol, gaya 1 = kapsul info. Isi dipilih lewat mask
     * (1 FPS, 2 CPU, 4 GPU, 8 baterai, 16 suhu); lebar chip menyesuaikan jumlah isi. Bisa digeser bebas (kecuali dikunci).
     */
    private final class FpsChip extends View {
        private int style, size, mask = 1, acc = Color.rgb(166, 183, 255);
        private int fps = 0, cpu = 0, gpu = -1, bat = 0;
        private float tmp = 0;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), lab = new Paint(Paint.ANTI_ALIAS_FLAG), val = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final android.graphics.RectF rf = new android.graphics.RectF();
        private float scale = 1f, dx0, dy0;
        private boolean dragging;

        FpsChip(Context c) {
            super(c);
            lab.setTypeface(Typeface.DEFAULT_BOLD); val.setTypeface(Typeface.DEFAULT_BOLD);
        }

        void cfg(int st, int sz, int mk, String accName) {
            boolean ch = st != style || sz != size || mk != mask;
            style = st; size = sz; mask = mk; acc = accColor(accName);
            scale = sz == 0 ? 0.85f : (sz == 2 ? 1.25f : 1f);
            if (ch) requestLayout();
            invalidate();
        }

        /** FS|cpu%|gpu%|cpuMHz|cpuMax|gpuMHz|fps */
        void setData(String line) {
            try {
                String[] p = line.trim().split("\\|");
                if (p.length < 7) return;
                int nf = Math.max(0, Math.min(240, Math.round(Float.parseFloat(p[6]))));
                int nc = Math.max(0, Math.min(100, Math.round(Float.parseFloat(p[1]))));
                int ng = Math.round(Float.parseFloat(p[2]));
                ng = ng < 0 ? -1 : Math.min(100, ng);
                if (nf != fps || nc != cpu || ng != gpu) { fps = nf; cpu = nc; gpu = ng; invalidate(); }
            } catch (Throwable ignored) { }
        }

        /** ST|mode|ingame|therm|pkg|cpuMHz|gpuMHz|suhu|baterai|... */
        void setSt(String line) {
            try {
                String[] p = line.trim().split("\\|");
                if (p.length < 9 || !p[0].equals("ST")) return;
                float nt = Float.parseFloat(p[7]); int nb = Math.max(0, Math.min(100, Math.round(Float.parseFloat(p[8]))));
                if (nt != tmp || nb != bat) { tmp = nt; bat = nb; invalidate(); }
            } catch (Throwable ignored) { }
        }

        /** Terapkan posisi tersimpan (persen dari ruang gerak) ke layout params. */
        void place(WindowManager.LayoutParams lp) {
            measure(MeasureSpec.UNSPECIFIED, MeasureSpec.UNSPECIFIED);
            int[] sc = screenSize();
            int rw = Math.max(1, sc[0] - getMeasuredWidth()), rh = Math.max(1, sc[1] - getMeasuredHeight());
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            lp.x = Math.round(rw * sp.getInt("fov_fx", 500) / 1000f);
            lp.y = Math.round(rh * sp.getInt("fov_fy", 0) / 1000f);
        }

        private void repos() {
            if (dragging) return;
            try {
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
                if (lp == null) return;
                place(lp); wm().updateViewLayout(this, lp);
            } catch (Throwable ignored) { }
        }

        @Override protected void onSizeChanged(int w, int h, int ow, int oh) { super.onSizeChanged(w, h, ow, oh); if (ow != 0) post(new Runnable() { @Override public void run() { repos(); } }); }
        @Override protected void onConfigurationChanged(android.content.res.Configuration c) { super.onConfigurationChanged(c); post(new Runnable() { @Override public void run() { repos(); } }); }

        @Override public boolean onTouchEvent(MotionEvent e) {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
            if (lp == null) return false;
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN: dragging = true; dx0 = e.getRawX() - lp.x; dy0 = e.getRawY() - lp.y; return true;
                case MotionEvent.ACTION_MOVE: {
                    int[] sc = screenSize();
                    lp.x = Math.max(0, Math.min(sc[0] - getWidth(), Math.round(e.getRawX() - dx0)));
                    lp.y = Math.max(0, Math.min(sc[1] - getHeight(), Math.round(e.getRawY() - dy0)));
                    try { wm().updateViewLayout(this, lp); } catch (Throwable ignored) { }
                    return true;
                }
                case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: {
                    dragging = false;
                    int[] sc = screenSize();
                    int rw = Math.max(1, sc[0] - getWidth()), rh = Math.max(1, sc[1] - getHeight());
                    ctx.getSharedPreferences(PREF, 0).edit().putInt("fov_fx", Math.round(1000f * lp.x / rw)).putInt("fov_fy", Math.round(1000f * lp.y / rh)).apply();
                    return true;
                }
            }
            return false;
        }

        private float f(float v) { return dp(1) * v * scale; }
        private float depth() { return style == 1 ? 0 : f(3); }
        private void paints() {
            if (style == 1) { val.setTextSize(f(11.5f)); lab.setTextSize(f(10.5f)); }
            else { val.setTextSize(f(12.5f)); lab.setTextSize(f(7.5f)); }
        }
        private int[] bits() {
            int n = 0; int[] b = new int[5];
            for (int i = 0; i < 5; i++) if ((mask & (1 << i)) != 0) b[n++] = i;
            int[] r = new int[n]; System.arraycopy(b, 0, r, 0, n); return r;
        }
        private final String[] LB0 = {"FPS", "CPU", "GPU", "BAT", "SUHU"};
        private final String[] WD = {"000", "100%", "100%", "100%", "99°"};

        private String valueOf(int k) {
            switch (k) {
                case 0: return fps > 0 ? String.valueOf(fps) : "--";
                case 1: return cpu + "%";
                case 2: return gpu < 0 ? "--" : gpu + "%";
                case 3: return bat > 0 ? bat + "%" : "--";
                default: return tmp > 0 ? Math.round(tmp) + "°" : "--";
            }
        }
        /** lebar satu segmen (tanpa padding/pemisah) */
        private float segW(int k) {
            if (style == 0) return lab.measureText(LB0[k]) + f(4) + val.measureText(WD[k]);
            switch (k) {
                case 0: return val.measureText("000 FPS");
                case 1: return lab.measureText("C") + f(3) + f(20) + f(3) + val.measureText("100%");
                case 2: return lab.measureText("G") + f(3) + f(6) + f(3) + val.measureText("100%");
                case 3: return f(9) + f(3) + val.measureText("100%");
                default: return val.measureText("99°C");
            }
        }
        private float sep() { return style == 0 ? f(11) : f(10); }

        @Override protected void onMeasure(int wms, int hms) {
            paints();
            int[] k = bits();
            Paint.FontMetrics fm = val.getFontMetrics();
            float th = fm.descent - fm.ascent, w = f(style == 0 ? 10 : 13) * 2, h;
            for (int i = 0; i < k.length; i++) w += segW(k[i]) + (i > 0 ? sep() : 0);
            h = style == 0 ? th + f(10) + depth() : th + f(11);
            setMeasuredDimension((int) Math.ceil(w), (int) Math.ceil(h));
        }

        @Override protected void onDraw(Canvas c) {
            paints();
            int[] k = bits();
            float w = getWidth(), d = depth(), h = getHeight() - d, r = style == 1 ? h / 2f : f(11);
            Paint.FontMetrics fm = val.getFontMetrics();
            float base = h / 2f - (fm.ascent + fm.descent) / 2f, cy = h / 2f;
            fill.setStyle(Paint.Style.FILL); fill.setShader(null);
            if (style == 0) {                                   // kotak 3D hitam menonjol
                rf.set(0, d, w, h + d); fill.setColor(0xFF000000); c.drawRoundRect(rf, r, r, fill);
                rf.set(0, d + f(1.8f), w, h + d + f(1.4f)); fill.setColor(0x55000000); c.drawRoundRect(rf, r, r, fill);
                rf.set(0, 0, w, h);
                fill.setShader(new android.graphics.LinearGradient(0, 0, 0, h, 0xFF3C4044, 0xFF0C0D0F, android.graphics.Shader.TileMode.CLAMP));
                c.drawRoundRect(rf, r, r, fill); fill.setShader(null);
                fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(1)));
                fill.setColor(0x38FFFFFF); rf.set(f(0.8f), f(0.8f), w - f(0.8f), h - f(0.8f)); c.drawRoundRect(rf, r, r, fill);
                fill.setColor(0xCC000000); rf.set(0, 0, w, h); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.FILL);
            } else {                                            // kapsul info
                rf.set(0, 0, w, h); fill.setColor(0xE0181A20); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(0.8f))); fill.setColor(0x26FFFFFF);
                rf.set(f(0.4f), f(0.4f), w - f(0.4f), h - f(0.4f)); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.FILL);
            }
            float x = f(style == 0 ? 10 : 13), pad = f(3);
            for (int i = 0; i < k.length; i++) {
                int q = k[i];
                if (i > 0) {
                    fill.setColor(0x33FFFFFF); fill.setStrokeWidth(Math.max(1f, f(1)));
                    c.drawLine(x - sep() / 2f, h * 0.28f, x - sep() / 2f, h * 0.72f, fill);
                }
                float sw = segW(q);
                if (style == 0) {
                    lab.setColor(0xFF9AA0A6); val.setColor(0xFFFFFFFF);
                    c.drawText(LB0[q], x, base, lab); c.drawText(valueOf(q), x + lab.measureText(LB0[q]) + f(4), base, val);
                } else if (q == 0) {
                    val.setColor(acc); c.drawText(valueOf(0) + " FPS", x, base, val);
                } else {
                    lab.setColor(0xFF9AA0A6); val.setColor(0xFFFFFFFF);
                    float xx = x;
                    if (q == 1) {
                        c.drawText("C", xx, base, lab); xx += lab.measureText("C") + pad;
                        float bw = f(20), bh = f(4);
                        rf.set(xx, cy - bh / 2, xx + bw, cy + bh / 2); fill.setColor(0x33FFFFFF); c.drawRoundRect(rf, bh / 2, bh / 2, fill);
                        rf.set(xx, cy - bh / 2, xx + Math.max(bh, bw * cpu / 100f), cy + bh / 2); fill.setColor(acc); c.drawRoundRect(rf, bh / 2, bh / 2, fill);
                        xx += bw + pad;
                    } else if (q == 2) {
                        c.drawText("G", xx, base, lab); xx += lab.measureText("G") + pad;
                        int ga = gpu < 0 ? 90 : 90 + Math.round(165f * gpu / 100f);
                        fill.setColor(Color.argb(ga, Color.red(acc), Color.green(acc), Color.blue(acc))); c.drawCircle(xx + f(3), cy, f(3), fill);
                        xx += f(6) + pad;
                    } else if (q == 3) {
                        float bwid = f(9), bhei = f(13);
                        fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(1))); fill.setColor(0xFFFFFFFF);
                        rf.set(xx, cy - bhei / 2 + f(1), xx + bwid, cy + bhei / 2); c.drawRoundRect(rf, f(2), f(2), fill);
                        fill.setStyle(Paint.Style.FILL); rf.set(xx + bwid * 0.3f, cy - bhei / 2, xx + bwid * 0.7f, cy - bhei / 2 + f(1.4f)); c.drawRect(rf, fill);
                        float inner = (bhei - f(3.4f)) * bat / 100f;
                        rf.set(xx + f(1.6f), cy + bhei / 2 - f(1.7f) - inner, xx + bwid - f(1.6f), cy + bhei / 2 - f(1.7f)); fill.setColor(bat <= 20 ? 0xFFFF6B6B : 0xFFFFFFFF); c.drawRect(rf, fill);
                        xx += bwid + pad;
                    }
                    c.drawText(q == 4 ? (tmp > 0 ? Math.round(tmp) + "°C" : "--") : valueOf(q), xx, base, val);
                }
                x += sw + sep();
            }
        }
    }

    // ---------------------------------------------------------------- sampler cepat (beban CPU/GPU asli + FPS), hanya saat panel terbuka
    private String fastPk;

    /** Sampler hidup hanya bila dibutuhkan: panel terbuka atau overlay FPS aktif (di dalam game). */
    private void syncFast() {
        boolean need = want() && (panel != null || fovOn(ctx));
        if (!need) { if (fastPk != null) stopFast(); return; }
        if (fastPk == null || !fastPk.equals(pkg)) startFast();
    }

    private void startFast() {
        stopFast();
        final int gen = ++fastGen;
        final String pk = pkg;
        fastPk = pk;
        new Thread(new Runnable() {
            @Override public void run() {
                Process p = null;
                try {
                    String arg = (pk != null && pk.matches("[A-Za-z0-9._]+")) ? pk : "";
                    p = Root.stream("exec </dev/null; " + Root.RS + " fastloop " + arg);
                    synchronized (SwipePanel.this) { if (gen == fastGen) fast = p; else { p.destroy(); return; } }
                    java.io.BufferedReader br = new java.io.BufferedReader(new java.io.InputStreamReader(p.getInputStream()));
                    String l;
                    while (gen == fastGen && (l = br.readLine()) != null) {
                        if (!l.startsWith("FS|")) continue;
                        final String line = l;
                        ui.post(new Runnable() { @Override public void run() {
                            if (gen != fastGen) return;
                            WebView w = panel;
                            if (w != null) w.evaluateJavascript("window.SP_FS&&window.SP_FS(" + JSONObject.quote(line) + ")", null);
                            FpsChip ch = chip;
                            if (ch != null) ch.setData(line);
                        } });
                    }
                } catch (Throwable ignored) { }
                try { if (p != null) p.destroy(); } catch (Throwable ignored) { }
            }
        }).start();
    }

    private synchronized void stopFast() {
        fastGen++;
        fastPk = null;
        if (fast != null) { try { fast.destroy(); } catch (Throwable ignored) { } fast = null; }
    }

    /** Jembatan JS: hanya perintah modul yang dikenal; angka divalidasi. Perintah dikirim ke shell root yang selalu hidup (tanpa memulai `su` baru tiap ketukan). */
    /** Cache status ikut berubah begitu perintah dikirim, supaya panel yang dibuka lagi tidak menampilkan nilai lama. */
    private void patchCache(String c) {
        try {
            String[] a = c.split(" ");
            String k = null, v = null;
            if (a[0].equals("mode") && a.length > 1) { k = "MODE"; v = "MODE|" + a[1]; }
            else if (a[0].equals("refresh") && a.length > 1) { k = "RHZ"; v = "RHZ|" + a[1]; }
            else if (a[0].equals("feat") && a.length > 2) { k = "FEAT|" + a[1] + "|"; v = k + a[2]; }
            if (k == null) return;
            StringBuilder sb = new StringBuilder();
            boolean done = false;
            for (String l : statusCache.split("\n")) {
                if (l.length() == 0) continue;
                if (l.startsWith(k.endsWith("|") ? k : k + "|")) { if (!done) sb.append(v).append('\n'); done = true; }
                else sb.append(l).append('\n');
            }
            if (!done) sb.append(v).append('\n');
            statusCache = sb.toString();
        } catch (Throwable ignored) { }
    }

    private final class Bridge {
        @JavascriptInterface public void run(final int id, final String cmd) {
            final String c = cmd == null ? "" : cmd.trim();
            if (!CMD.matcher(c).matches()) { reply(id, "ERR|perintah ditolak"); return; }
            // ramc lama: jalan di latar supaya perintah lain tidak mengantre di belakangnya
            boolean slow = c.startsWith("mode ") || c.startsWith("refresh ");
            boolean ok = (slow ? shMode : sh).send(Root.BIN + " " + c + " </dev/null >/dev/null 2>&1" + (c.equals("ramc") ? " &" : ""));
            if (ok) patchCache(c);
            reply(id, ok ? "OK" : "ERR|root tidak bisa dihubungi");
        }
        @JavascriptInterface public String fovGet() { return fovJson(); }
        @JavascriptInterface public void fovSet(final boolean on, final int style, final int size, final int mask, final boolean lock) {
            ctx.getSharedPreferences(PREF, 0).edit().putBoolean("fov_on", on)
                    .putInt("fov_style", Math.max(0, Math.min(1, style))).putInt("fov_size", Math.max(0, Math.min(2, size)))
                    .putInt("fov_mask", Math.max(1, Math.min(31, mask))).putBoolean("fov_lock", lock).apply();
            ui.post(new Runnable() { @Override public void run() { updateChip(); syncFast(); } });
        }
        @JavascriptInterface public void fovReset() {
            ctx.getSharedPreferences(PREF, 0).edit().putInt("fov_fx", 500).putInt("fov_fy", 0).apply();
            ui.post(new Runnable() { @Override public void run() { updateChip(); } });
        }
        @JavascriptInterface public void close() {
            ui.post(new Runnable() { @Override public void run() { closePanel(); update(); } });
        }
        @JavascriptInterface public void bright(final int v) {
            final int n = Math.max(1, Math.min(255, v));
            sh.send("settings put system screen_brightness_mode 0; settings put system screen_brightness " + n);
        }
        @JavascriptInterface public void vol(final int pct) {
            ui.post(new Runnable() { @Override public void run() {
                try {
                    AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
                    int mx = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
                    am.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(mx * Math.max(0, Math.min(100, pct)) / 100f), 0);
                } catch (Throwable ignored) { }
            } });
        }
        /** Pengaturan crosshair (JSON) dari panel: disimpan dan langsung digambar. */
        @JavascriptInterface public void xh(final String json) {
            try {
                JSONObject o = new JSONObject(json);
                ctx.getSharedPreferences(PREF, 0).edit().putString("xh", o.toString()).apply();
            } catch (Throwable t) { return; }
            ui.post(new Runnable() { @Override public void run() { updateCross(); } });
        }
    }

    private static final Pattern CMD = Pattern.compile(
            "mode (perf|balance|eco)|feat (framepace|fpsrec|dnd|fpsgooff|nothermal) (on|off)|refresh (60|90|120)|ramc");

    private void reply(final int id, final String res) {
        ui.post(new Runnable() {
            @Override public void run() {
                WebView w = panel;
                if (w != null) w.evaluateJavascript("window.__spres&&window.__spres(" + id + "," + JSONObject.quote(res) + ")", null);
            }
        });
    }
}
