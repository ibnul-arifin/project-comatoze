package com.comatoze;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.drawable.GradientDrawable;
import android.widget.LinearLayout;
import android.widget.TextView;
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

    // ---- Gagang geser yang bisa diatur: panjang & kepekaan 0..100 (50 = tampilan/rasa bawaan sebelum fitur ini ada) ----
    private static int pct(int v) { return Math.max(0, Math.min(100, v)); }
    public static int edgeLen(Context c) { return pct(c.getSharedPreferences(PREF, 0).getInt("edge_len", 50)); }
    public static int edgeSens(Context c) { return pct(c.getSharedPreferences(PREF, 0).getInt("edge_sens", 50)); }
    /** JSON untuk UI: {"side":0|1,"len":0..100,"sens":0..100}. */
    public static String edgeJson(Context c) {
        return "{\"side\":" + side(c) + ",\"len\":" + edgeLen(c) + ",\"sens\":" + edgeSens(c) + "}";
    }
    /** Simpan sisi/panjang/kepekaan (nilai di luar batas dirapikan) lalu pasang ulang gagang. */
    public static void setEdge(Context c, int side, int len, int sens) {
        c.getSharedPreferences(PREF, 0).edit().putInt("side", side == 1 ? 1 : 0).putInt("edge_len", pct(len)).putInt("edge_sens", pct(sens)).apply();
        get(c).refresh();
    }
    /** Ukuran-ukuran turunan (dp). Pada 50% semuanya sama persis dengan nilai tetap versi sebelumnya. */
    private static float lerp(float a, float b, int p) { return a + (b - a) * p / 100f; }
    private static int geoSig(Context c) { return edgeLen(c) * 1000 + edgeSens(c); }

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
    private int outMiss;
    private String chipSig = "";
    private volatile String pkg = "";
    private volatile String lastSt = "";
    private EdgeView edge;
    private CrossView cross;
    private WebView panel;
    private int edgeSide = -1;
    private int edgeGeo = -1;   // tanda panjang+kepekaan saat gagang dipasang; berubah -> pasang ulang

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
                // penanda game bisa berkedip sesaat: baru dianggap keluar game setelah 5 status berturut-turut kosong (~10 dtk)
                // try/catch: exception di runnable thread utama = proses mati = gagang, chip & notifikasi ikut hilang
                try {
                    if (g) { outMiss = 0; inGame = true; } else if (++outMiss >= 15) inGame = false;   // ~30 dtk tanpa penanda game baru dianggap keluar (status sesaat kosong tidak menyembunyikan gagang)
                    startWatch();
                    FpsChip ch0 = chip; if (ch0 != null) ch0.setSt(lastSt);
                    if (g && pk.length() > 0) pkg = pk;
                    String[] sa = lastSt.split("\\|", -1);
                    if (sa.length > 17) macroSync(sa[17].trim());
                    update();
                    WebView w = panel;
                    if (w != null && lastSt.length() > 0) w.evaluateJavascript("window.SP_ST&&window.SP_ST(" + JSONObject.quote(lastSt) + ")", null);
                } catch (Throwable ignored) { }
            }
        });
    }

    /** Bahasa berubah: bangun ulang WebView panel supaya teks dimuat dari awal dalam bahasa baru. */
    public static void langChanged(Context c) {
        final SwipePanel sp = get(c);
        sp.ui.post(new Runnable() { @Override public void run() { try { sp.destroyWarm(); sp.update(); } catch (Throwable ignored) { } } });
    }
    /** Penjaga: tiap 4 dtk pastikan gagang/chip masih terpasang (sistem bisa melepas jendela overlay tanpa kabar). */
    private boolean watchOn;
    private final Runnable watchR = new Runnable() {
        @Override public void run() {
            try { update(); } catch (Throwable ignored) { }
            ui.postDelayed(this, 4000);
        }
    };
    private void startWatch() { if (watchOn) return; watchOn = true; ui.postDelayed(watchR, 4000); }

    public void refresh() { ui.post(new Runnable() { @Override public void run() { update(); } }); }

    public void shutdown() {
        ui.post(new Runnable() { @Override public void run() { ui.removeCallbacks(watchR); watchOn = false; closePanel(); hideFw(); hideMacroChip(); hidePads(); hideEdge(); hideCross(); hideChip(); destroyWarm(); stopFast(); sh.close(); shMode.close(); } });
    }

    private boolean want() { return enabled(ctx) && canDraw(ctx) && inGame; }

    private void update() {
        if (want()) {
            int s = side(ctx);
            if (edge != null && (edgeSide != s || edgeGeo != geoSig(ctx))) hideEdge();
            fitEdge();
            if (edge == null && panel == null) showEdge();
            preload();
            updateCross();
            updateChip();
            updateMacroChip();
            updatePads();
            syncFast();
        } else {
            closePanel();
            hideFw();
            hideMacroChip();
            hidePads();
            fwRestoreLater();
            hideEdge();
            hideCross();
            hideChip();
            destroyWarm();
            stopFast();
        }
    }

    // ---------------------------------------------------------------- gagang tepi
    /** Gagang tepi: tab tebal yang menjorok keluar dari sisi layar; dua sudut luar melengkung tajam, bagian tengah lurus. */
    private final class EdgeView extends View {
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final android.graphics.Path path = new android.graphics.Path();
        private final boolean right;
        private final float lenDp;      // panjang tab yang digambar (dp), dari pengaturan
        boolean lifted, moving, seen;   // seen: sudah pernah terpasang (addView bersifat asinkron, jadi "belum terpasang" sesaat setelah addView itu normal)
        EdgeView(Context c, boolean right, float lenDp) { super(c); this.right = right; this.lenDp = lenDp; setLayerType(LAYER_TYPE_SOFTWARE, null); }
        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; }
        @Override protected void onDraw(Canvas c) {
            int w = getWidth(), h = getHeight();
            float th = dp(11), len = Math.min(h - dp(4), dp(Math.round(lenDp))), rad = dp(9);
            float y0 = (h - len) / 2f, y1 = y0 + len;
            float xe = right ? w : 0, xo = right ? w - th : th;          // xe = tepi layar, xo = sisi luar tab
            float dir = right ? -1 : 1;
            path.reset();
            path.moveTo(xe, y0);
            path.lineTo(xo - dir * rad, y0);
            path.quadTo(xo, y0, xo, y0 + rad);                           // sudut melengkung 1
            path.lineTo(xo, y1 - rad);                                   // sisi lurus
            path.quadTo(xo, y1, xo - dir * rad, y1);                     // sudut melengkung 2
            path.lineTo(xe, y1);
            path.close();
            int a = accColor(accResolved(ctx));
            p.setStyle(Paint.Style.FILL);
            p.setShadowLayer(dp(4), dir * dp(1), dp(1) * 1.5f, 0x99000000);
            p.setShader(new android.graphics.LinearGradient(xe, 0, xo, 0, Color.argb(235, Color.red(a) * 3 / 4, Color.green(a) * 3 / 4, Color.blue(a) * 3 / 4), Color.argb(255, Math.min(255, Color.red(a) + 40), Math.min(255, Color.green(a) + 40), Math.min(255, Color.blue(a) + 40)), android.graphics.Shader.TileMode.CLAMP));
            c.drawPath(path, p);
            p.clearShadowLayer(); p.setShader(null);
            p.setStyle(Paint.Style.STROKE); p.setStrokeWidth(Math.max(1f, dp(1)));
            p.setColor(lifted ? 0xFFFFFFFF : 0x66FFFFFF);
            c.drawPath(path, p);
        }
        @Override protected void onLayout(boolean changed, int l, int t, int rr, int b) {
            super.onLayout(changed, l, t, rr, b);
            if (Build.VERSION.SDK_INT >= 29) {
                try { setSystemGestureExclusionRects(Collections.singletonList(new Rect(0, 0, rr - l, b - t))); } catch (Throwable ignored) { }
            }
        }
        /** Layar berputar (game ganti orientasi): hitung ulang posisi gagang SEKARANG, jangan menunggu status berikutnya. */
        @Override protected void onConfigurationChanged(android.content.res.Configuration nc) {
            super.onConfigurationChanged(nc);
            ui.post(new Runnable() { @Override public void run() { fitEdge(); } });
        }
    }

    /** Panjang tab (dp) & tinggi jendelanya: 50% = 80 dp / 100 dp seperti sebelum bisa diatur. */
    private float edgeLenDp() { return lerp(30, 130, edgeLen(ctx)); }
    private int edgeHeight() { return dp(Math.round(edgeLenDp()) + 20); }

    @SuppressLint("ClickableViewAccessibility")
    private int edgeY(int hh) {
        int[] sc = screenSize();
        return Math.round((sc[1] - hh) * ctx.getSharedPreferences(PREF, 0).getInt("edge_y", 500) / 1000f);
    }

    /**
     * Gagang diletakkan dengan posisi piksel absolut. Setelah layar berputar atau ukurannya berubah, posisi lama bisa jatuh di LUAR layar
     * (gagang "tidak muncul"). Dipanggil tiap status dan saat konfigurasi berubah: pasang ulang bila dilepas sistem, dan rapikan posisinya.
     */
    private void fitEdge() {
        EdgeView v = edge;
        if (v == null || v.moving) return;
        try {
            if (!v.isAttachedToWindow()) {
                // belum pernah terpasang = masih menunggu addView selesai (biarkan); sudah pernah terpasang lalu lepas = dilepas sistem, showEdge() memasang yang baru
                if (v.seen) { try { wm().removeViewImmediate(v); } catch (Throwable ignored) { } edge = null; edgeSide = -1; }
                return;
            }
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) v.getLayoutParams();
            int y = edgeY(edgeHeight());
            if (Math.abs(lp.y - y) > 2) { lp.y = y; wm().updateViewLayout(v, lp); }
        } catch (Throwable ignored) { }
    }

    private void showEdge() {
        try {
            final boolean right = side(ctx) == 1;
            final EdgeView v = new EdgeView(ctx, right, edgeLenDp());
            final int hh = edgeHeight();
            final int sn = edgeSens(ctx);   // kepekaan: 50 = nilai lama (zona sentuh 26 dp, mulai 8 dp, ketuk 18 dp, lepas 110 dp / 450 dp per dtk)
            final int zoneW = dp(Math.round(lerp(20, 32, sn))), startD = dp(Math.round(lerp(11, 5, sn))), needD = dp(Math.round(lerp(24, 12, sn)));
            final int commitD = dp(Math.round(lerp(150, 70, sn))), velD = dp(Math.round(lerp(650, 250, sn)));
            final WindowManager.LayoutParams lp = new WindowManager.LayoutParams(zoneW, hh, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                            | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                            | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                    PixelFormat.TRANSLUCENT);
            lp.gravity = Gravity.TOP | (right ? Gravity.END : Gravity.START);
            lp.x = 0;
            // landscape: tempel sampai ujung layar, termasuk area poni/cutout
            try {
                if (android.os.Build.VERSION.SDK_INT >= 30) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
                else if (android.os.Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            } catch (Throwable ignored) { }
            lp.y = edgeY(hh);
            final int need = needD;
            final Runnable lift = new Runnable() { @Override public void run() { v.moving = true; v.lifted = true; v.invalidate(); try { v.performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS); } catch (Throwable ignored) { } } };
            v.setOnTouchListener(new View.OnTouchListener() {
                float dx, dy; boolean fired, drag; android.view.VelocityTracker vt; float lastIn;
                @Override public boolean onTouch(View view, MotionEvent e) {
                    switch (e.getActionMasked()) {
                        case MotionEvent.ACTION_DOWN:
                            dx = e.getRawX(); dy = e.getRawY(); fired = false; drag = false; lastIn = 0; v.moving = false; ui.postDelayed(lift, 380);
                            if (vt != null) vt.recycle();
                            vt = android.view.VelocityTracker.obtain(); vt.addMovement(e);
                            return true;
                        case MotionEvent.ACTION_MOVE: {
                            if (v.moving) {
                                // tahan lalu geser: pindahkan gagang ke mana saja di tepi (sisi kiri/kanan ikut posisi jari)
                                int[] sc = screenSize();
                                lp.y = Math.max(0, Math.min(sc[1] - hh, Math.round(e.getRawY() - hh / 2f)));
                                lp.gravity = Gravity.TOP | (e.getRawX() > sc[0] / 2f ? Gravity.END : Gravity.START);
                                try { wm().updateViewLayout(v, lp); } catch (Throwable ignored) { }
                                return true;
                            }
                            if (vt != null) vt.addMovement(e);
                            if (Math.hypot(e.getRawX() - dx, e.getRawY() - dy) > startD) ui.removeCallbacks(lift);
                            if (fired) return true;
                            float mx = e.getRawX() - dx;
                            float inward = right ? -mx : mx;
                            if (!drag && inward > startD && Math.abs(e.getRawY() - dy) < inward * 1.5f) {
                                ui.removeCallbacks(lift);
                                if (dragBegin()) drag = true;
                                else if (inward > need) { fired = true; openPanel(); return true; }
                            }
                            if (drag) { lastIn = inward; dragMove(inward / ctx.getResources().getDisplayMetrics().density); }
                            return true;
                        }
                        case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL:
                            ui.removeCallbacks(lift);
                            if (drag) {
                                drag = false;
                                float vin = 0;
                                if (vt != null) { vt.addMovement(e); vt.computeCurrentVelocity(1000); vin = right ? -vt.getXVelocity() : vt.getXVelocity(); }
                                boolean ok = e.getActionMasked() == MotionEvent.ACTION_UP && (lastIn > commitD || vin > velD);
                                dragEnd(ok);
                                fired = true;
                                if (vt != null) { vt.recycle(); vt = null; }
                                return true;
                            }
                            if (vt != null) { vt.recycle(); vt = null; }
                            if (v.moving) {
                                v.moving = false; v.lifted = false;
                                int[] sc = screenSize();
                                boolean nr = (lp.gravity & Gravity.END) == Gravity.END;
                                ctx.getSharedPreferences(PREF, 0).edit().putInt("edge_y", Math.round(1000f * lp.y / Math.max(1, sc[1] - hh))).putInt("side", nr ? 1 : 0).apply();
                                v.invalidate();
                                if (nr != right) { hideEdge(); update(); }
                                return true;
                            }
                            if (e.getActionMasked() == MotionEvent.ACTION_UP && !fired && Math.hypot(e.getRawX() - dx, e.getRawY() - dy) < dp(6)) openPanel();   // ketuk gagang = buka juga
                            return true;
                        default: return true;
                    }
                }
            });
            wm().addView(v, lp);
            edge = v;
            edgeSide = right ? 1 : 0;
            edgeGeo = geoSig(ctx);
        } catch (Throwable t) { edge = null; edgeSide = -1; edgeGeo = -1; }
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
    // Kedua shell memuat fungsi skrip SEKALI (Root.LIB_INIT) lalu tiap ketukan fitur/refresh = panggil fungsi di subshell (tanpa memulai sh + parse skrip 200+ KB lagi).
    private final Root.Shell sh = new Root.Shell(Root.LIB_INIT);     // fitur & lain-lain
    private final Root.Shell shMode = new Root.Shell(Root.LIB_INIT); // mode/refresh: lambat, jangan menahan antrean fitur
    private volatile boolean stBusy;
    private volatile long stAt;
    private final java.util.HashMap<String, String> labels = new java.util.HashMap<String, String>();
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
            refreshStatus(true);
            // Nyalakan `su` + muat skrip sekarang (latar), bukan saat ketukan pertama.
            cmdPool.execute(new Runnable() { @Override public void run() { try { sh.warm(); shMode.warm(); } catch (Throwable ignored) { } } });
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

    /**
     * Ambil `pstatus` di latar (proses `su` baru + skrip); hasilnya dikirim ke panel kapan pun sudah siap.
     * Dulu dijalankan di SETIAP geser/buka, persis saat jari bergerak, dan bisa menumpuk. Sekarang: satu per satu, paling sering tiap 10 dtk
     * (cache sudah ikut berubah tiap ketukan lewat patchCache), dan dijalankan setelah animasi buka selesai.
     */
    private void refreshStatus(boolean force) {
        if (stBusy || (!force && statusCache.length() > 0 && android.os.SystemClock.elapsedRealtime() - stAt < 10000)) return;
        stBusy = true;
        cmdPool.execute(new Runnable() {
            @Override public void run() {
                try {
                    final long t0 = System.currentTimeMillis();
                    final String st = Root.exec(Root.BIN + " pstatus", 15).out();
                    if (st.length() == 0) return;
                    statusCache = st;
                    stAt = android.os.SystemClock.elapsedRealtime();
                    ui.post(new Runnable() { @Override public void run() {
                        WebView w = panel;
                        if (w != null) w.evaluateJavascript("window.SP_STATUS&&window.SP_STATUS(" + JSONObject.quote(statusCache) + "," + t0 + ")", null);
                    } });
                } catch (Throwable ignored) {
                } finally { stBusy = false; }
            }
        });
    }

    private void refreshStatusLater() {
        ui.postDelayed(new Runnable() { @Override public void run() { refreshStatus(false); } }, 700);
    }

    private void setTouchable(View v, boolean on) {
        try {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) v.getLayoutParams();
            if (on) lp.flags &= ~WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE; else lp.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            wm().updateViewLayout(v, lp);
        } catch (Throwable ignored) { }
    }


    // ---- geser mengikuti jari: panel ikut bergerak 1:1 dengan jari (hanya transform di WebView), dilepas = selesai buka / batal
    private boolean frameQ; private float dragIn, dragSent = Float.NaN;
    private boolean dragBegin() {
        if (panel != null || !want() || warm == null || !warmLoaded) return false;
        try {
            warm.setVisibility(View.VISIBLE);
            dragSent = Float.NaN;
            sendInit(warm, true);
            return true;
        } catch (Throwable t) { return false; }
    }
    private void dragMove(float inDp) {
        dragIn = inDp;
        if (frameQ) return;
        frameQ = true;
        android.view.Choreographer.getInstance().postFrameCallback(new android.view.Choreographer.FrameCallback() {
            @Override public void doFrame(long t) {
                frameQ = false;
                WebView w = warm;
                float v = Math.round(dragIn * 10) / 10f;
                if (v == dragSent) return;   // jari diam: tidak perlu panggilan lintas-proses ke renderer
                dragSent = v;
                if (w != null && panel == null) w.evaluateJavascript("window.SP_DRAG&&window.SP_DRAG(" + v + ")", null);
            }
        });
    }
    private void dragEnd(boolean commit) {
        final WebView w = warm;
        if (w == null) return;
        w.evaluateJavascript("window.SP_DEND&&window.SP_DEND(" + commit + ")", null);
        if (commit) {
            try {
                hideEdge();
                setTouchable(w, true);
                panel = w;
                syncFast();
                refreshStatusLater();
            } catch (Throwable e) { closePanel(); update(); }
        } else {
            ui.postDelayed(new Runnable() { @Override public void run() {
                if (panel == null && warm == w) {
                    try { w.evaluateJavascript("window.SP_HIDE&&window.SP_HIDE()", null); w.setVisibility(View.INVISIBLE); } catch (Throwable ignored) { }
                }
            } }, 240);
        }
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
            refreshStatusLater();
        } catch (Throwable e) { closePanel(); update(); }
    }

    private void sendInit(WebView v) { sendInit(v, false); }

    private void sendInit(WebView v, boolean drag) {
        try {
            JSONObject o = new JSONObject();
            if (drag) o.put("drag", 1);
            o.put("status", statusCache);
            o.put("st", lastSt);
            o.put("mac", macroSt);
            o.put("side", side(ctx));
            o.put("fg", pkg);
            o.put("label", label(pkg));
            o.put("acc", accResolved(ctx));
            o.put("lang", Lang.en(ctx) ? "en" : "id");
            o.put("xh", xhCfg());
            o.put("fov", new JSONObject(fovJson()));
            try { o.put("bright", Settings.System.getInt(ctx.getContentResolver(), Settings.System.SCREEN_BRIGHTNESS)); } catch (Throwable ignored) { }
            try {
                AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
                int mx = Math.max(1, am.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
                o.put("vol", Math.round(100f * (float) Math.pow(am.getStreamVolume(AudioManager.STREAM_MUSIC) / (float) mx, 1 / 1.6)));
            } catch (Throwable ignored) { }
            v.evaluateJavascript("window.SP_INIT&&window.SP_INIT(" + o.toString() + ")", null);
        } catch (Throwable ignored) { }
    }

    /** Nama aplikasi di-cache: tanya PackageManager (binder) di thread UI tiap geser/buka itu mahal. Hanya dipanggil dari thread UI. */
    private String label(String p) {
        if (p == null) return "";
        String h = labels.get(p);
        if (h != null) return h;
        try {
            android.content.pm.PackageManager pm = ctx.getPackageManager();
            h = String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(p, 0)));
        } catch (Throwable t) { h = p; }
        labels.put(p, h);
        return h;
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

    // ---------------------------------------------------------------- daftar putih floating app + rekam layar
    private java.util.ArrayList<String> fwGet() {
        java.util.ArrayList<String> l = new java.util.ArrayList<String>();
        String s = ctx.getSharedPreferences(PREF, 0).getString("fw_list", "");
        for (String x : s.split(",")) if (x.length() > 0 && l.size() < 10) l.add(x);
        return l;
    }
    private void fwPut(java.util.ArrayList<String> l) {
        StringBuilder b = new StringBuilder();
        for (String x : l) { if (b.length() > 0) b.append(','); b.append(x); }
        ctx.getSharedPreferences(PREF, 0).edit().putString("fw_list", b.toString()).apply();
    }
    // ---------------------------------------------------------------- macro sentuhan: chip kontrol + status
    private String macroSt = "0";               // "0" | "r:<mulai>" | "p:<mulai>:<ke>:<dari>" (dari 0 = tanpa batas)
    private long macroLockUntil;
    private boolean macroLockIdle;
    private MacroChip mchip;

    private static String two(long v) { return v < 10 ? "0" + v : String.valueOf(v); }

    /** Status dari modul (kolom ke-18 baris ST). Selama kunci aktif, nilai lama yang basi diabaikan supaya chip tidak berkedip. */
    private void macroSync(String f) {
        if (f == null || f.length() == 0) return;
        boolean active = !"0".equals(f);
        if (android.os.SystemClock.elapsedRealtime() < macroLockUntil) {
            if (active != macroLockIdle) macroLockUntil = 0;   // sudah sesuai permintaan: pakai nilai asli dari modul
            else return;                                         // masih nilai lama: tunggu
        }
        setMacroSt(f);
    }
    private void setMacroSt(String f) {
        boolean was = !"0".equals(macroSt), now = !"0".equals(f);
        macroSt = f;
        if (was && !now) ui.postDelayed(new Runnable() { @Override public void run() { refreshStatus(true); } }, 700);   // rekaman baru tersimpan: muat ulang daftar
        updateMacroChip();
    }
    private void macroLock(boolean idle, String st) {
        macroSt = st; macroLockIdle = idle;
        macroLockUntil = android.os.SystemClock.elapsedRealtime() + 3500;
        updateMacroChip();
    }
    private void macroRecNow() {
        if (!"0".equals(macroSt)) return;
        final String mark = "r:" + System.currentTimeMillis() / 1000;
        macroLock(false, mark);
        // jeda singkat: panel sedang menutup, ketukan penutupnya jangan ikut terekam; bila chip sudah diketuk berhenti, rekaman dibatalkan
        ui.postDelayed(new Runnable() { @Override public void run() {
            if (mark.equals(macroSt)) sh.send(Root.RS + " macro rec </dev/null >/dev/null 2>&1");
        } }, 650);
    }
    private void macroPlayNow(String name, int speed, int loops, int gap) {
        if (!"0".equals(macroSt) || name == null || !name.matches("[A-Za-z0-9_-]{1,24}")) return;
        speed = Math.max(25, Math.min(400, speed));
        loops = Math.max(0, Math.min(9999, loops));
        gap = Math.max(0, Math.min(60000, gap));
        macroLock(false, "p:" + System.currentTimeMillis() / 1000 + ":1:" + loops);
        sh.send(Root.RS + " macro play " + name + " " + speed + " " + loops + " " + gap + " 900 </dev/null >/dev/null 2>&1");
    }
    private void macroStopNow() {
        boolean wasRec = macroSt.startsWith("r:");
        macroLock(true, "0");
        sh.send(Root.RS + " macro stop </dev/null >/dev/null 2>&1");
        if (wasRec) {   // berkas disimpan sesaat setelah berhenti: muat ulang daftar dua kali
            Runnable r = new Runnable() { @Override public void run() { refreshStatus(true); } };
            ui.postDelayed(r, 900);
            ui.postDelayed(r, 2600);
        }
    }
    private void macroDelNow(String name) {
        if (name == null || !name.matches("[A-Za-z0-9_-]{1,24}")) return;
        sh.send(Root.RS + " macro del " + name + " </dev/null >/dev/null 2>&1");
        StringBuilder sb = new StringBuilder();
        for (String l : statusCache.split("\n")) {
            if (sb.length() > 0) sb.append('\n');
            if (l.startsWith("MACROS|")) {
                StringBuilder m = new StringBuilder();
                for (String e : l.substring(7).split(",")) {
                    if (e.length() == 0 || e.startsWith(name + ":")) continue;
                    if (m.length() > 0) m.append(',');
                    m.append(e);
                }
                sb.append("MACROS|").append(m);
            } else sb.append(l);
        }
        statusCache = sb.toString();
    }

    private void hideMacroChip() {
        if (mchip == null) return;
        try { wm().removeView(mchip); } catch (Throwable ignored) { }
        mchip = null;
    }

    private void updateMacroChip() {
        if (!want() || "0".equals(macroSt)) { hideMacroChip(); return; }
        try {
            if (mchip != null && mchip.seen && !mchip.isAttachedToWindow()) { try { wm().removeViewImmediate(mchip); } catch (Throwable ignored) { } mchip = null; }
            boolean add = mchip == null;
            if (add) mchip = new MacroChip(ctx);
            mchip.setState(macroSt, accColor(accResolved(ctx)));
            if (!add) return;
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    PixelFormat.TRANSLUCENT);
            lp.gravity = Gravity.TOP | Gravity.START;
            mchip.place(lp);
            wm().addView(mchip, lp);
        } catch (Throwable t) { mchip = null; }
    }

    /** Pil kecil di layar saat merekam/memutar macro: titik merah + waktu (rekam) atau ke/dari (putar) + kotak stop. Ketuk = berhenti, geser = pindah. */
    private final class MacroChip extends View {
        boolean seen;
        private boolean dragging, moved;
        private int kind, it, its, lastLen = -1;
        private long since, downT;
        private int acc = Color.rgb(166, 183, 255);
        private float dx0, dy0;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), txt = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rf = new RectF();
        private final Path tri = new Path();
        private final Runnable tick = new Runnable() { @Override public void run() { if (kind != 0) { invalidate(); postDelayed(this, 500); } } };

        MacroChip(Context c) { super(c); txt.setTypeface(Typeface.DEFAULT_BOLD); }

        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; removeCallbacks(tick); post(tick); }
        @Override protected void onDetachedFromWindow() { super.onDetachedFromWindow(); removeCallbacks(tick); }

        void setState(String f, int accent) {
            int k = 0, a = 0, b = 0;
            long st = 0;
            try {
                String[] q = f.split(":");
                if ("r".equals(q[0]) && q.length >= 2) { k = 1; st = Long.parseLong(q[1]); }
                else if ("p".equals(q[0]) && q.length >= 4) { k = 2; st = Long.parseLong(q[1]); a = Integer.parseInt(q[2]); b = Integer.parseInt(q[3]); }
            } catch (Throwable ignored) { k = 0; }
            kind = k; since = st; it = a; its = b; acc = accent;
            int len = label().length();
            if (len != lastLen) { lastLen = len; requestLayout(); }
            invalidate();
        }

        private String label() {
            if (kind == 1) { long e = Math.max(0, System.currentTimeMillis() / 1000 - since); return two(e / 60) + ":" + two(e % 60); }
            return it + "/" + (its == 0 ? "\u221E" : String.valueOf(its));
        }

        @Override protected void onMeasure(int wms, int hms) {
            float u = ctx.getResources().getDisplayMetrics().density;
            txt.setTextSize(u * 12.5f);
            float tw = Math.max(txt.measureText(label()), txt.measureText(kind == 1 ? "00:00" : "00/00"));
            setMeasuredDimension(Math.round(u * 45 + tw), Math.round(u * 28));
        }

        @Override protected void onDraw(Canvas c) {
            float u = ctx.getResources().getDisplayMetrics().density;
            float w = getWidth(), h = getHeight(), r = h / 2f, cy = h / 2f;
            fill.setStyle(Paint.Style.FILL); fill.setColor(0xE61D2230);
            rf.set(0, 0, w, h); c.drawRoundRect(rf, r, r, fill);
            fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, u)); fill.setColor(0x33FFFFFF);
            rf.set(0.5f, 0.5f, w - 0.5f, h - 0.5f); c.drawRoundRect(rf, r, r, fill);
            fill.setStyle(Paint.Style.FILL);
            float x = u * 10;
            if (kind == 1) {
                boolean on = (System.currentTimeMillis() / 500) % 2 == 0;
                fill.setColor(on ? 0xFFFF3B30 : 0x99FF3B30);
                c.drawCircle(x + u * 4.5f, cy, u * 4.5f, fill);
            } else {
                fill.setColor(acc);
                tri.reset(); tri.moveTo(x, cy - u * 5f); tri.lineTo(x + u * 9f, cy); tri.lineTo(x, cy + u * 5f); tri.close();
                c.drawPath(tri, fill);
            }
            txt.setTextSize(u * 12.5f); txt.setColor(0xFFFFFFFF);
            android.graphics.Paint.FontMetrics fm = txt.getFontMetrics();
            c.drawText(label(), x + u * 15, cy - (fm.ascent + fm.descent) / 2f, txt);
            fill.setColor(0xFFFFFFFF);
            rf.set(w - u * 20, cy - u * 5, w - u * 10, cy + u * 5);
            c.drawRoundRect(rf, u * 2, u * 2, fill);
        }

        void place(WindowManager.LayoutParams lp) {
            measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED);
            int[] sc = screenSize();
            int rw = Math.max(1, sc[0] - getMeasuredWidth()), rh = Math.max(1, sc[1] - getMeasuredHeight());
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            lp.x = Math.round(rw * sp.getInt("mc_fx", 500) / 1000f);
            int fy = sp.getInt("mc_fy", -1);
            lp.y = fy < 0 ? Math.min(rh, dp(46)) : Math.round(rh * fy / 1000f);   // bawaan: tepat di bawah chip FPS
        }
        private void repos() {
            if (dragging) return;
            try {
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
                if (lp == null) return;
                place(lp);
                wm().updateViewLayout(this, lp);
            } catch (Throwable ignored) { }
        }
        @Override protected void onSizeChanged(int w, int h, int ow, int oh) { super.onSizeChanged(w, h, ow, oh); if (ow != 0) post(new Runnable() { @Override public void run() { repos(); } }); }

        @Override public boolean onTouchEvent(MotionEvent e) {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
            if (lp == null) return false;
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN: dragging = true; moved = false; downT = System.currentTimeMillis(); dx0 = e.getRawX() - lp.x; dy0 = e.getRawY() - lp.y; return true;
                case MotionEvent.ACTION_MOVE: {
                    if (Math.abs(e.getRawX() - dx0 - lp.x) > dp(6) || Math.abs(e.getRawY() - dy0 - lp.y) > dp(6)) moved = true;
                    if (!moved) return true;
                    int[] sc = screenSize();
                    lp.x = Math.max(0, Math.min(sc[0] - getWidth(), Math.round(e.getRawX() - dx0)));
                    lp.y = Math.max(0, Math.min(sc[1] - getHeight(), Math.round(e.getRawY() - dy0)));
                    try { wm().updateViewLayout(this, lp); } catch (Throwable ignored) { }
                    return true;
                }
                case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: {
                    dragging = false;
                    if (e.getActionMasked() == MotionEvent.ACTION_UP && !moved && System.currentTimeMillis() - downT < 600) { macroStopNow(); return true; }
                    if (!moved) return true;
                    int[] sc = screenSize();
                    int rw = Math.max(1, sc[0] - getWidth()), rh = Math.max(1, sc[1] - getHeight());
                    ctx.getSharedPreferences(PREF, 0).edit().putInt("mc_fx", Math.round(1000f * lp.x / rw)).putInt("mc_fy", Math.round(1000f * lp.y / rh)).apply();
                    return true;
                }
            }
            return false;
        }
    }

    // ---------------------------------------------------------------- tombol mengambang makro: R = rekam, P = putar, T = sentuhan berulang
    private PadView padR, padP, padT;
    private TargetMark tmark;
    private int padInt(String k, int d) { return ctx.getSharedPreferences(PREF, 0).getInt(k, d); }

    private void updatePads() {
        boolean w = want();
        padR = syncPad(padR, w && padInt("pad_r", 0) == 1, 'R', 0);
        padP = syncPad(padP, w && padInt("pad_p", 0) == 1, 'P', 1);
        padT = syncPad(padT, w && padInt("pad_t", 0) == 1, 'T', 2);
        boolean showT = w && padInt("pad_t", 0) == 1;
        if (!showT) { if (tmark != null) { try { wm().removeView(tmark); } catch (Throwable ignored) { } tmark = null; } return; }
        try {
            int[] sc = screenSize();
            int sz = dp(30);
            int x = Math.round(sc[0] * padInt("tap_x", 500) / 1000f) - sz / 2, y = Math.round(sc[1] * padInt("tap_y", 500) / 1000f) - sz / 2;
            if (tmark != null && tmark.seen && !tmark.isAttachedToWindow()) { try { wm().removeViewImmediate(tmark); } catch (Throwable ignored) { } tmark = null; }
            WindowManager.LayoutParams lp;
            if (tmark == null) {
                tmark = new TargetMark(ctx);
                lp = new WindowManager.LayoutParams(sz, sz, overlayType(),
                        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                        PixelFormat.TRANSLUCENT);
                lp.gravity = Gravity.TOP | Gravity.START;
                lp.x = x; lp.y = y;
                wm().addView(tmark, lp);
            } else {
                lp = (WindowManager.LayoutParams) tmark.getLayoutParams();
                if (lp != null && (lp.x != x || lp.y != y)) { lp.x = x; lp.y = y; wm().updateViewLayout(tmark, lp); }
            }
        } catch (Throwable t) { tmark = null; }
    }

    private void hidePads() {
        padR = syncPad(padR, false, 'R', 0);
        padP = syncPad(padP, false, 'P', 1);
        padT = syncPad(padT, false, 'T', 2);
        if (tmark != null) { try { wm().removeView(tmark); } catch (Throwable ignored) { } tmark = null; }
    }

    private PadView syncPad(PadView v, boolean show, char id, int slot) {
        if (!show) {
            if (v != null) { try { wm().removeView(v); } catch (Throwable ignored) { } }
            return null;
        }
        try {
            if (v != null && v.seen && !v.isAttachedToWindow()) { try { wm().removeViewImmediate(v); } catch (Throwable ignored) { } v = null; }
            if (v != null) { v.invalidate(); return v; }
            PadView nv = new PadView(ctx, id, slot);
            int sz = dp(48);
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(sz, sz, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    PixelFormat.TRANSLUCENT);
            lp.gravity = Gravity.TOP | Gravity.START;
            nv.place(lp);
            wm().addView(nv, lp);
            return nv;
        } catch (Throwable t) { return null; }
    }

    private String padMacroName() {
        String n = ctx.getSharedPreferences(PREF, 0).getString("pad_mac", "");
        if (n != null && n.matches("[A-Za-z0-9_-]{1,24}")) return n;
        for (String l : statusCache.split("\n")) {
            if (!l.startsWith("MACROS|")) continue;
            String[] m = l.substring(7).split(",");
            if (m.length > 0 && m[0].length() > 0) return m[0].split(":")[0];
        }
        return "";
    }

    /** Titik sasaran (permil layar arah sekarang) -> permil layar alami panel sentuh, sesuai rotasi. */
    private int[] naturalPm(int xp, int yp) {
        switch (wm().getDefaultDisplay().getRotation()) {
            case android.view.Surface.ROTATION_90: return new int[]{yp, 1000 - xp};
            case android.view.Surface.ROTATION_180: return new int[]{1000 - xp, 1000 - yp};
            case android.view.Surface.ROTATION_270: return new int[]{1000 - yp, xp};
            default: return new int[]{xp, yp};
        }
    }

    private void tapStart() {
        if (!"0".equals(macroSt)) return;
        SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
        int cps = Math.max(1, Math.min(40, sp.getInt("tap_cps", 10)));
        int hold = Math.max(10, Math.min(500, sp.getInt("tap_hold", 30)));
        int[] n = naturalPm(sp.getInt("tap_x", 500), sp.getInt("tap_y", 500));
        int gap = Math.max(0, 1000 / cps - hold);
        macroLock(false, "p:" + System.currentTimeMillis() / 1000 + ":1:0");
        sh.send(Root.RS + " macro tapgen " + n[0] + " " + n[1] + " " + hold + " </dev/null >/dev/null 2>&1; "
                + Root.RS + " macro play zz_tap 100 0 " + gap + " 0 </dev/null >/dev/null 2>&1");
    }

    private void padClick(char id) {
        boolean idle = "0".equals(macroSt);
        if (id == 'R') { if (idle) macroRecNow(); else macroStopNow(); }
        else if (id == 'P') {
            if (!idle) { macroStopNow(); return; }
            String n = padMacroName();
            if (n.length() == 0) { fwToast("Belum ada rekaman macro", "No macro recorded yet"); return; }
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            macroPlayNow(n, sp.getInt("mc_speed", 100), sp.getInt("mc_loops", 1), sp.getInt("mc_gap", 300));
        } else if (id == 'T') { if (idle) tapStart(); else macroStopNow(); }
    }

    /** Titik sasaran auto-tap: cincin kecil, tidak menerima sentuhan (sentuhan tembus ke game). */
    private final class TargetMark extends View {
        boolean seen;
        private final Paint pt = new Paint(Paint.ANTI_ALIAS_FLAG);
        TargetMark(Context c) { super(c); }
        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; }
        @Override protected void onDraw(Canvas c) {
            float u = ctx.getResources().getDisplayMetrics().density, w = getWidth() / 2f;
            pt.setStyle(Paint.Style.STROKE); pt.setStrokeWidth(u * 2f); pt.setColor(accColor(accResolved(ctx)));
            c.drawCircle(w, w, w - u * 3, pt);
            pt.setStyle(Paint.Style.FILL); c.drawCircle(w, w, u * 2.2f, pt);
        }
    }

    /** Tombol bulat mengambang. Ketuk = aksi; T mode tahan: tahan = mengetuk berulang. Geser = pindah posisi. */
    private final class PadView extends View {
        boolean seen;
        private final char id;
        private final int slot;
        private boolean dragging, moved, started;
        private long downT;
        private float dx0, dy0;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), txt = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Runnable startHold = new Runnable() { @Override public void run() { if (!moved && "0".equals(macroSt)) { started = true; tapStart(); } } };

        PadView(Context c, char id, int slot) { super(c); this.id = id; this.slot = slot; txt.setTypeface(Typeface.DEFAULT_BOLD); txt.setTextAlign(Paint.Align.CENTER); }
        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; }

        void place(WindowManager.LayoutParams lp) {
            int[] sc = screenSize();
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            int rw = Math.max(1, sc[0] - lp.width), rh = Math.max(1, sc[1] - lp.height);
            int fx = sp.getInt("pad_" + id + "_fx", -1), fy = sp.getInt("pad_" + id + "_fy", -1);
            lp.x = fx < 0 ? Math.round(rw * 0.92f) : Math.round(rw * fx / 1000f);
            lp.y = fy < 0 ? Math.round(rh * (0.30f + 0.2f * slot)) : Math.round(rh * fy / 1000f);
        }

        @Override protected void onDraw(Canvas c) {
            float u = ctx.getResources().getDisplayMetrics().density, r = getWidth() / 2f;
            boolean on = id == 'R' ? macroSt.startsWith("r:") : macroSt.startsWith("p:");
            int acc = accColor(accResolved(ctx));
            fill.setStyle(Paint.Style.FILL); fill.setColor(on ? (id == 'R' ? 0xF0D32F2F : acc) : 0xC81D2230);
            c.drawCircle(r, r, r - u, fill);
            fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(u * 1.5f); fill.setColor(on ? 0xFFFFFFFF : 0x55FFFFFF);
            c.drawCircle(r, r, r - u, fill);
            txt.setTextSize(u * 17f); txt.setColor(0xFFFFFFFF);
            android.graphics.Paint.FontMetrics fm = txt.getFontMetrics();
            c.drawText(String.valueOf(id), r, r - (fm.ascent + fm.descent) / 2f, txt);
        }

        @Override public boolean onTouchEvent(MotionEvent e) {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
            if (lp == null) return false;
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    dragging = true; moved = false; started = false; downT = System.currentTimeMillis();
                    dx0 = e.getRawX() - lp.x; dy0 = e.getRawY() - lp.y;
                    if (id == 'T' && padInt("tap_mode", 0) == 0) postDelayed(startHold, 170);
                    return true;
                case MotionEvent.ACTION_MOVE: {
                    if (Math.abs(e.getRawX() - dx0 - lp.x) > dp(10) || Math.abs(e.getRawY() - dy0 - lp.y) > dp(10)) {
                        if (!moved) { removeCallbacks(startHold); if (started) { started = false; macroStopNow(); } }
                        moved = true;
                    }
                    if (!moved) return true;
                    int[] sc = screenSize();
                    lp.x = Math.max(0, Math.min(sc[0] - getWidth(), Math.round(e.getRawX() - dx0)));
                    lp.y = Math.max(0, Math.min(sc[1] - getHeight(), Math.round(e.getRawY() - dy0)));
                    try { wm().updateViewLayout(this, lp); } catch (Throwable ignored) { }
                    return true;
                }
                case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: {
                    dragging = false;
                    removeCallbacks(startHold);
                    if (started) { started = false; macroStopNow(); return true; }
                    if (moved) {
                        int[] sc = screenSize();
                        int rw = Math.max(1, sc[0] - getWidth()), rh = Math.max(1, sc[1] - getHeight());
                        ctx.getSharedPreferences(PREF, 0).edit().putInt("pad_" + id + "_fx", Math.round(1000f * lp.x / rw)).putInt("pad_" + id + "_fy", Math.round(1000f * lp.y / rh)).apply();
                        return true;
                    }
                    boolean holdMode = id == 'T' && padInt("tap_mode", 0) == 0;
                    if (e.getActionMasked() == MotionEvent.ACTION_UP && !holdMode && System.currentTimeMillis() - downT < 600) padClick(id);
                    return true;
                }
            }
            return false;
        }
    }

    // ---------------------------------------------------------------- screenshot (root screencap, panel sudah menutup)
    private boolean shotRun() {
        try {
            return Root.exec("d=/sdcard/Pictures/Screenshots; mkdir -p $d; f=$d/Comatoze_$(date +%Y%m%d_%H%M%S).png; "
                    + "screencap -p $f && chmod 666 $f && { am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file://$f >/dev/null 2>&1; echo shot-ok; }", 12).out().contains("shot-ok");
        } catch (Throwable t) { return false; }
    }
    private void shotNow() {
        cmdPool.execute(new Runnable() {
            @Override public void run() {
                final boolean ok = shotRun();
                ui.post(new Runnable() { @Override public void run() { fwToast(ok ? "Screenshot tersimpan" : "Screenshot gagal", ok ? "Screenshot saved" : "Screenshot failed"); } });
            }
        });
    }
    private void fwToast(String id, String en) {
        try { android.widget.Toast.makeText(ctx, Lang.en(ctx) ? en : id, android.widget.Toast.LENGTH_SHORT).show(); } catch (Throwable ignored) { }
    }

    // ---------------------------------------------------------------- jendela mengambang: bebas digeser & diubah ukurannya
    // Sistem yang memegang jendelanya; kita hanya mengirim satu perintah ukuran saat jari dilepas (dan sesekali selama menggeser).
    // Tidak ada lagi ukuran paksa berulang, dan setelan global freeform hanya diubah bila belum aktif (nilai awalnya dicatat lalu dikembalikan).
    private final java.util.HashMap<String, String> fwIcons = new java.util.HashMap<String, String>();
    private boolean brOk = true, brModeSet;
    private int fwTask = -1;
    private String fwComp = "";
    private final int[] fwB = new int[4];          // batas jendela yang kita ketahui (px): kiri, atas, kanan, bawah
    private View fwCap, fwGrip;
    private WindowManager.LayoutParams fwCapLp, fwGripLp;
    private long fwSent;
    private boolean fwRestoreSched;
    private static final Pattern FW_RECT = Pattern.compile("Rect\\((-?\\d+), (-?\\d+) - (-?\\d+), (-?\\d+)\\)");

    /** Kirim batas jendela ke sistem. Dua bentuk argumen karena ROM berbeda (4 angka terpisah atau l,t,r,b). */
    private void fwApply(boolean force) {
        long now = android.os.SystemClock.uptimeMillis();
        if (fwTask < 0 || (!force && now - fwSent < 90)) return;
        fwSent = now;
        String a = fwB[0] + " " + fwB[1] + " " + fwB[2] + " " + fwB[3];
        String c = fwB[0] + "," + fwB[1] + "," + fwB[2] + "," + fwB[3];
        sh.send("( am task resize " + fwTask + " " + a + " || am task resize " + fwTask + " " + c + " ) </dev/null >/dev/null 2>&1");
    }

    /** Jaga jendela tetap di dalam layar dan tidak lebih kecil dari ukuran minimum. */
    private void fwClamp() {
        int[] sc = screenSize();
        int w = Math.max(dp(150), Math.min(sc[0], fwB[2] - fwB[0]));
        int h = Math.max(dp(110), Math.min(sc[1], fwB[3] - fwB[1]));
        fwB[0] = Math.max(0, Math.min(sc[0] - w, fwB[0]));
        fwB[1] = Math.max(0, Math.min(sc[1] - h, fwB[1]));
        fwB[2] = fwB[0] + w;
        fwB[3] = fwB[1] + h;
    }

    private void fwScale(float k) {
        int cx = (fwB[0] + fwB[2]) / 2, cy = (fwB[1] + fwB[3]) / 2;
        int w = Math.round((fwB[2] - fwB[0]) * k), h = Math.round((fwB[3] - fwB[1]) * k);
        fwB[0] = cx - w / 2; fwB[1] = cy - h / 2; fwB[2] = fwB[0] + w; fwB[3] = fwB[1] + h;
        fwClamp(); fwLayoutCtl(); fwApply(true);
    }

    private void fwFull() {
        if (fwTask >= 0 && fwComp.length() > 0) sh.send("( am task set-windowing-mode " + fwTask + " 1; am start -n '" + fwComp + "' --windowingMode 1 ) </dev/null >/dev/null 2>&1");
        hideFw();
    }

    private void hideFw() {
        try { if (fwCap != null) wm().removeView(fwCap); } catch (Throwable ignored) { }
        try { if (fwGrip != null) wm().removeView(fwGrip); } catch (Throwable ignored) { }
        fwCap = null; fwGrip = null;
    }

    /** Pasang bar geser (di atas jendela) dan pegangan pojok kanan-bawah sesuai batas jendela saat ini. */
    private void fwLayoutCtl() {
        int capH = dp(30);
        if (fwCapLp != null) {
            fwCapLp.width = Math.max(dp(150), fwB[2] - fwB[0]);
            fwCapLp.x = fwB[0];
            fwCapLp.y = Math.max(0, fwB[1] - capH);
            if (fwCap != null && fwCap.isAttachedToWindow()) { try { wm().updateViewLayout(fwCap, fwCapLp); } catch (Throwable ignored) { } }
        }
        if (fwGripLp != null) {
            fwGripLp.x = Math.max(0, fwB[2] - dp(30));
            fwGripLp.y = Math.max(0, fwB[3] - dp(30));
            if (fwGrip != null && fwGrip.isAttachedToWindow()) { try { wm().updateViewLayout(fwGrip, fwGripLp); } catch (Throwable ignored) { } }
        }
    }

    private void fwShow() {
        hideFw();
        try {
            final int capH = dp(30);
            final int flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                    | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS;
            LinearLayout row = new LinearLayout(ctx);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            GradientDrawable g = new GradientDrawable();
            g.setColor(0xF01B1D24);
            g.setCornerRadii(new float[]{dp(10), dp(10), dp(10), dp(10), 0, 0, 0, 0});
            g.setStroke(dp(1), 0x33A6B7FF);
            row.setBackground(g);
            TextView grab = new TextView(ctx);
            grab.setText("\u2022  \u2022  \u2022"); grab.setTextColor(0xFF8A93B8); grab.setTextSize(13); grab.setGravity(Gravity.CENTER);
            row.addView(grab, new LinearLayout.LayoutParams(0, capH, 1f));
            String[] lb = {"\u2212", "+", "\u2922", "\u2715"};
            for (int i = 0; i < lb.length; i++) {
                final int k = i;
                TextView b = new TextView(ctx);
                b.setText(lb[i]); b.setTextColor(0xFFA6B7FF); b.setTextSize(16); b.setGravity(Gravity.CENTER);
                row.addView(b, new LinearLayout.LayoutParams(dp(34), capH));
                b.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View v) {
                    if (k == 0) fwScale(0.85f); else if (k == 1) fwScale(1.18f); else if (k == 2) fwFull(); else hideFw();
                } });
            }
            // geser jendela: tahan area titik-titik lalu seret ke mana saja
            grab.setOnTouchListener(new View.OnTouchListener() {
                float ox, oy; int l0, t0;
                @Override public boolean onTouch(View v, MotionEvent e) {
                    switch (e.getActionMasked()) {
                        case MotionEvent.ACTION_DOWN: ox = e.getRawX(); oy = e.getRawY(); l0 = fwB[0]; t0 = fwB[1]; return true;
                        case MotionEvent.ACTION_MOVE: {
                            int w = fwB[2] - fwB[0], h = fwB[3] - fwB[1];
                            fwB[0] = l0 + Math.round(e.getRawX() - ox); fwB[1] = t0 + Math.round(e.getRawY() - oy);
                            fwB[2] = fwB[0] + w; fwB[3] = fwB[1] + h;
                            fwClamp(); fwLayoutCtl(); fwApply(false);
                            return true;
                        }
                        case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: fwApply(true); return true;
                    }
                    return false;
                }
            });
            TextView grip = new TextView(ctx);
            grip.setText("\u25E2"); grip.setTextColor(0xFFA6B7FF); grip.setTextSize(15); grip.setGravity(Gravity.CENTER);
            GradientDrawable gg = new GradientDrawable();
            gg.setColor(0xB31B1D24); gg.setCornerRadius(dp(8));
            grip.setBackground(gg);
            // ubah ukuran: seret pegangan di pojok kanan-bawah
            grip.setOnTouchListener(new View.OnTouchListener() {
                float ox, oy; int r0, b0;
                @Override public boolean onTouch(View v, MotionEvent e) {
                    switch (e.getActionMasked()) {
                        case MotionEvent.ACTION_DOWN: ox = e.getRawX(); oy = e.getRawY(); r0 = fwB[2]; b0 = fwB[3]; return true;
                        case MotionEvent.ACTION_MOVE: {
                            int[] sc = screenSize();
                            fwB[2] = Math.max(fwB[0] + dp(150), Math.min(sc[0], r0 + Math.round(e.getRawX() - ox)));
                            fwB[3] = Math.max(fwB[1] + dp(110), Math.min(sc[1], b0 + Math.round(e.getRawY() - oy)));
                            fwClamp(); fwLayoutCtl(); fwApply(false);
                            return true;
                        }
                        case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: fwApply(true); return true;
                    }
                    return false;
                }
            });
            fwCapLp = new WindowManager.LayoutParams(Math.max(dp(150), fwB[2] - fwB[0]), capH, overlayType(), flags, PixelFormat.TRANSLUCENT);
            fwCapLp.gravity = Gravity.TOP | Gravity.START;
            fwGripLp = new WindowManager.LayoutParams(dp(30), dp(30), overlayType(), flags, PixelFormat.TRANSLUCENT);
            fwGripLp.gravity = Gravity.TOP | Gravity.START;
            fwLayoutCtl();
            wm().addView(row, fwCapLp); fwCap = row;
            wm().addView(grip, fwGripLp); fwGrip = grip;
        } catch (Throwable ignored) { }
    }

    /** Catat nilai awal setelan global lalu nyalakan hanya bila belum aktif (supaya tidak mengubah-ubah mode jendela game tanpa perlu). */
    private void fwFlag(StringBuilder s, String key, String pref) {
        int cur = 0;
        try { cur = Settings.Global.getInt(ctx.getContentResolver(), key, 0); } catch (Throwable ignored) { }
        if (cur == 1) return;
        SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
        if (!sp.contains(pref)) sp.edit().putInt(pref, cur).apply();
        s.append("settings put global ").append(key).append(" 1; ");
    }

    private void fwRestore() {
        SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
        StringBuilder s = new StringBuilder();
        if (sp.contains("fw_o_ff")) s.append("settings put global enable_freeform_support ").append(sp.getInt("fw_o_ff", 0)).append("; ");
        if (sp.contains("fw_o_fr")) s.append("settings put global force_resizable_activities ").append(sp.getInt("fw_o_fr", 0)).append("; ");
        if (s.length() == 0) return;
        sp.edit().remove("fw_o_ff").remove("fw_o_fr").apply();
        sh.send(s.toString());
    }

    /** Game sudah tidak di depan: kembalikan setelan freeform ke nilai awal (setelah jeda, supaya kedipan status tidak memicunya). */
    private void fwRestoreLater() {
        SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
        if (fwRestoreSched || (!sp.contains("fw_o_ff") && !sp.contains("fw_o_fr"))) return;
        fwRestoreSched = true;
        ui.postDelayed(new Runnable() { @Override public void run() { fwRestoreSched = false; if (!want()) fwRestore(); } }, 20000);
    }

    private void fwLaunch(String p, String c) {
        hideFw();
        fwTask = -1; fwComp = c;
        StringBuilder s = new StringBuilder();
        fwFlag(s, "enable_freeform_support", "fw_o_ff");
        fwFlag(s, "force_resizable_activities", "fw_o_fr");
        s.append("am start -n '").append(c).append("' --windowingMode 5 >/dev/null 2>&1 || cmd activity start-activity -n '").append(c).append("' --windowingMode 5 >/dev/null 2>&1");
        sh.send(s.toString());
        fwFind(p, 0);
    }

    /** Cari id task jendela yang baru dibuka dan batasnya (dumpsys), lalu pasang kontrol. Dicoba sampai 4x karena sebagian ROM baru mengakui task setelah animasi buka. */
    private void fwFind(final String p, final int tries) {
        ui.postDelayed(new Runnable() {
            @Override public void run() {
                cmdPool.execute(new Runnable() {
                    @Override public void run() {
                        int id = -1;
                        int[] b = null;
                        try {
                            String o = Root.exec("dumpsys activity recents 2>/dev/null | grep \"A=[0-9]*:" + p + " \" | head -n 1 | sed -n 's/.*#\\([0-9]*\\) .*/\\1/p'", 8).out().trim();
                            id = Integer.parseInt(o);
                            String r = Root.exec("dumpsys activity activities 2>/dev/null | grep -A60 \"#" + id + " \" | grep -m1 -o 'mBounds=Rect([^)]*)'", 8).out();
                            java.util.regex.Matcher m = FW_RECT.matcher(r);
                            if (m.find()) b = new int[]{Integer.parseInt(m.group(1)), Integer.parseInt(m.group(2)), Integer.parseInt(m.group(3)), Integer.parseInt(m.group(4))};
                        } catch (Throwable ignored) { }
                        final int tid = id;
                        final int[] bb = b;
                        ui.post(new Runnable() { @Override public void run() { try { fwFound(p, tid, bb, tries); } catch (Throwable ignored) { } } });
                    }
                });
            }
        }, tries == 0 ? 1100 : 900);
    }

    private void fwFound(String p, int tid, int[] b, int tries) {
        if (!want()) return;
        if (tid < 0) {
            if (tries < 3) fwFind(p, tries + 1);
            else fwToast("Jendela belum terdeteksi", "Window not detected");
            return;
        }
        fwTask = tid;
        int[] sc = screenSize();
        boolean ok = b != null && b[2] - b[0] >= dp(100) && b[3] - b[1] >= dp(80)
                && b[0] >= -dp(10) && b[1] >= -dp(10) && b[2] <= sc[0] + dp(10) && b[3] <= sc[1] + dp(10)
                && (b[2] - b[0] < sc[0] * 0.97f || b[3] - b[1] < sc[1] * 0.97f);
        if (ok) {
            fwB[0] = b[0]; fwB[1] = b[1]; fwB[2] = b[2]; fwB[3] = b[3];   // pakai ukuran/posisi dari sistem apa adanya
            fwClamp();
        } else {   // belum melayang atau batas tidak terbaca: beri ukuran awal SEKALI, sesudah itu bebas
            int w = Math.round(sc[0] * 0.62f), h = Math.round(sc[1] * 0.62f);
            fwB[0] = (sc[0] - w) / 2; fwB[1] = (sc[1] - h) / 3; fwB[2] = fwB[0] + w; fwB[3] = fwB[1] + h;
            fwClamp();
            fwApply(true);
        }
        fwShow();
    }

    private String fwJson(java.util.List<String> l) {
        try {
            android.content.pm.PackageManager pm = ctx.getPackageManager();
            org.json.JSONArray a = new org.json.JSONArray();
            for (String p : l) {
                String n = p;
                try { n = String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(p, 0))); } catch (Throwable ignored) { }
                a.put(new JSONObject().put("p", p).put("l", n));
            }
            return a.toString();
        } catch (Throwable t) { return "[]"; }
    }
    private void scrToggleNow() {
        final String pk = pkg;
        if (pk == null || !pk.matches("[A-Za-z0-9._]+")) return;
        sh.send(Root.RS + " scrtoggle " + pk + " >/dev/null 2>&1");
    }

    private void hideChip() {
        chipSig = "";
        if (chip == null) return;
        try { wm().removeView(chip); } catch (Throwable ignored) { }
        chip = null;
    }

    private int[] screenSize() {
        android.util.DisplayMetrics dm = new android.util.DisplayMetrics();
        wm().getDefaultDisplay().getRealMetrics(dm);
        return new int[]{dm.widthPixels, dm.heightPixels};
    }

    private void updateChip() { updateChip(false); }

    private void updateChip(boolean force) {
        if (!want() || !fovOn(ctx)) { chipSig = ""; hideChip(); return; }
        try {   // sudah pernah terpasang lalu lepas = dilepas sistem: buang dan buat ulang (yang belum sempat terpasang dibiarkan)
            if (chip != null && chip.seen && !chip.isAttachedToWindow()) { try { wm().removeViewImmediate(chip); } catch (Throwable ignored) { } chip = null; chipSig = ""; }
        } catch (Throwable ignored) { }
        final String sig = fovJson() + accResolved(ctx);
        if (!force && chip != null && sig.equals(chipSig)) return;   // tidak ada perubahan: jangan sentuh jendela (mencegah chip melompat saat digeser)
        chipSig = sig;
        try {
            boolean add = chip == null;
            if (add) chip = new FpsChip(ctx);
            chip.cfg(fovInt("fov_style", 0, 1), fovInt("fov_size", 1, 2), fovMask(), accResolved(ctx));
            boolean lock = ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false);
            int flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                    | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                   ;
            WindowManager.LayoutParams lp = add ? new WindowManager.LayoutParams(WindowManager.LayoutParams.WRAP_CONTENT,
                    WindowManager.LayoutParams.WRAP_CONTENT, overlayType(), flags, PixelFormat.TRANSLUCENT)
                    : (WindowManager.LayoutParams) chip.getLayoutParams();
            lp.flags = flags;
            lp.gravity = Gravity.TOP | Gravity.START;
            if (android.os.Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            if (!chip.dragging) chip.place(lp);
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
        boolean seen;   // lihat EdgeView.seen
        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; }
        private int style, size, mask = 1, acc = Color.rgb(166, 183, 255);
        private int fps = 0, cpu = 0, gpu = -1, bat = 0;
        private float tmp = 0;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), lab = new Paint(Paint.ANTI_ALIAS_FLAG), val = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final android.graphics.RectF rf = new android.graphics.RectF();
        private float scale = 1f, dx0, dy0;
        private boolean dragging;
        private int zeroRun;
        private boolean scrOn, moved;
        private long downT;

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
                // FPS 0 sesaat (layer ganti/frame telat) tidak langsung jadi "--": tahan nilai terakhir ~3 dtk
                if (nf == 0 && fps > 0 && ++zeroRun < 10) nf = fps; else if (nf > 0) zeroRun = 0;
                if (nf != fps || nc != cpu || ng != gpu) { fps = nf; cpu = nc; gpu = ng; invalidate(); }
            } catch (Throwable ignored) { }
        }

        /** ST|mode|ingame|therm|pkg|cpuMHz|gpuMHz|suhu|baterai|... */
        void setSt(String line) {
            try {
                String[] p = line.trim().split("\\|");
                if (p.length < 9 || !p[0].equals("ST")) return;
                float nt = Float.parseFloat(p[7]); int nb = Math.max(0, Math.min(100, Math.round(Float.parseFloat(p[8]))));
                boolean sr = p.length > 14 && "1".equals(p[14]);
                if (nt != tmp || nb != bat || sr != scrOn) { tmp = nt; bat = nb; scrOn = sr; invalidate(); }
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
                case MotionEvent.ACTION_DOWN: dragging = true; moved = false; downT = System.currentTimeMillis(); dx0 = e.getRawX() - lp.x; dy0 = e.getRawY() - lp.y; return true;
                case MotionEvent.ACTION_MOVE: {
                    if (ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false)) return true;
                    if (Math.abs(e.getRawX() - dx0 - lp.x) > dp(6) || Math.abs(e.getRawY() - dy0 - lp.y) > dp(6)) moved = true;
                    if (!moved) return true;
                    int[] sc = screenSize();
                    lp.x = Math.max(0, Math.min(sc[0] - getWidth(), Math.round(e.getRawX() - dx0)));
                    lp.y = Math.max(0, Math.min(sc[1] - getHeight(), Math.round(e.getRawY() - dy0)));
                    try { wm().updateViewLayout(this, lp); } catch (Throwable ignored) { }
                    return true;
                }
                case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: {
                    dragging = false;
                    if (e.getActionMasked() == MotionEvent.ACTION_UP && !moved && System.currentTimeMillis() - downT < 450) { scrToggleNow(); return true; }
                    if (!moved) return true;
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
            if (style == 1) { val.setTextSize(f(12.5f)); lab.setTextSize(f(11f)); val.setFontFeatureSettings("tnum"); lab.setFontFeatureSettings("tnum"); }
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
        private float sep() { return style == 0 ? f(11) : f(18); }

        // gaya 0 = kotak membulat ringkas: tiap metrik satu sel (angka di atas, label kecil di bawah), maksimal 2-3 kolom
        private int cols(int n) { return n <= 1 ? 1 : (n <= 4 ? 2 : 3); }
        @Override public void draw(Canvas c) {
            super.draw(c);
            if (scrOn) {   // titik merah = sedang merekam layar
                fill.setStyle(Paint.Style.FILL); fill.setShader(null);
                fill.setColor(0xFFFFFFFF); c.drawCircle(getWidth() - f(6), f(6), f(4.6f), fill);
                fill.setColor(0xFFFF3B30); c.drawCircle(getWidth() - f(6), f(6), f(3.4f), fill);
            }
        }
        private float cellW() { return Math.max(val.measureText("100%"), lab.measureText("SUHU")) + f(10); }
        private float cellH() { Paint.FontMetrics a = val.getFontMetrics(), b = lab.getFontMetrics(); return (a.descent - a.ascent) + (b.descent - b.ascent) + f(8); }
        private void boxPaints() { boolean one = bits().length == 1; val.setTextSize(f(one ? 22f : 14f)); lab.setTextSize(f(one ? 9f : 8f)); }

        @Override protected void onMeasure(int wms, int hms) {
            paints();
            int[] k = bits();
            if (style == 0) {
                boxPaints();
                int c = cols(k.length), r = (k.length + c - 1) / c;
                setMeasuredDimension((int) Math.ceil(cellW() * c + f(8)), (int) Math.ceil(cellH() * r + f(8) + depth()));
                return;
            }
            Paint.FontMetrics fm = val.getFontMetrics();
            float th = fm.descent - fm.ascent, w = f(style == 0 ? 10 : 16) * 2, h;
            for (int i = 0; i < k.length; i++) w += segW(k[i]) + (i > 0 ? sep() : 0);
            h = style == 0 ? th + f(10) + depth() : th + f(14);
            setMeasuredDimension((int) Math.ceil(w), (int) Math.ceil(h));
        }

        private void drawBox(Canvas c, int[] k) {
            boxPaints();
            float w = getWidth(), d = depth(), h = getHeight() - d, r = f(16);
            fill.setStyle(Paint.Style.FILL); fill.setShader(null);
            rf.set(0, d, w, h + d); fill.setColor(0xFF000000); c.drawRoundRect(rf, r, r, fill);
            rf.set(0, d + f(1.8f), w, h + d + f(1.4f)); fill.setColor(0x55000000); c.drawRoundRect(rf, r, r, fill);
            rf.set(0, 0, w, h);
            fill.setShader(new android.graphics.LinearGradient(0, 0, 0, h, 0xFF3C4044, 0xFF0C0D0F, android.graphics.Shader.TileMode.CLAMP));
            c.drawRoundRect(rf, r, r, fill); fill.setShader(null);
            fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(1)));
            fill.setColor(0x38FFFFFF); rf.set(f(0.8f), f(0.8f), w - f(0.8f), h - f(0.8f)); c.drawRoundRect(rf, r, r, fill);
            fill.setStyle(Paint.Style.FILL);
            int cn = cols(k.length);
            float cw = cellW(), ch = cellH();
            Paint.FontMetrics a = val.getFontMetrics(), b = lab.getFontMetrics();
            val.setTextAlign(Paint.Align.CENTER); lab.setTextAlign(Paint.Align.CENTER);
            for (int i = 0; i < k.length; i++) {
                float cx = f(4) + cw * (i % cn) + cw / 2f, top = f(4) + ch * (i / cn);
                val.setColor(k[i] == 0 ? acc : 0xFFFFFFFF); lab.setColor(0xFF9AA0A6);
                c.drawText(valueOf(k[i]), cx, top + f(2) - a.ascent, val);
                c.drawText(LB0[k[i]], cx, top + f(2) + (a.descent - a.ascent) + f(1) - b.ascent, lab);
            }
            val.setTextAlign(Paint.Align.LEFT); lab.setTextAlign(Paint.Align.LEFT);
        }

        @Override protected void onDraw(Canvas c) {
            paints();
            int[] k = bits();
            if (style == 0) { drawBox(c, k); return; }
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
                rf.set(0, 0, w, h); fill.setColor(0xE61D2230); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(0.8f))); fill.setColor(0x14FFFFFF);
                rf.set(f(0.4f), f(0.4f), w - f(0.4f), h - f(0.4f)); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.FILL);
            }
            float x = f(style == 0 ? 10 : 16), pad = f(3);
            for (int i = 0; i < k.length; i++) {
                int q = k[i];
                if (i > 0) {
                    fill.setStyle(Paint.Style.FILL); fill.setColor(0xFF7F869A);
                    c.drawCircle(x - sep() / 2f, cy, f(1.7f), fill);
                }
                float sw = segW(q);
                if (style == 0) {
                    lab.setColor(0xFF9AA0A6); val.setColor(0xFFFFFFFF);
                    c.drawText(LB0[q], x, base, lab); c.drawText(valueOf(q), x + lab.measureText(LB0[q]) + f(4), base, val);
                } else if (q == 0) {
                    val.setColor(acc); c.drawText(valueOf(0) + " FPS", x, base, val);
                } else {
                    lab.setColor(0xFFA3A8BA); val.setColor(0xFFFFFFFF);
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
                if (apiFast(gen, pk)) return;   // jalur berkas (tanpa su); tidak tersedia -> jalur lama di bawah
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
                            try {   // exception di thread utama mematikan proses (gagang/chip/notifikasi ikut hilang)
                                WebView w = panel;
                                if (w != null) w.evaluateJavascript("window.SP_FS&&window.SP_FS(" + JSONObject.quote(line) + ")", null);
                                FpsChip ch = chip;
                                if (ch != null) ch.setData(line);
                            } catch (Throwable ignored) { }
                        } });
                    }
                } catch (Throwable ignored) { }
                try { if (p != null) p.destroy(); } catch (Throwable ignored) { }
                // sampler mati sendiri (bukan dihentikan): nyalakan lagi supaya chip/panel tidak beku
                if (gen == fastGen) ui.postDelayed(new Runnable() { @Override public void run() {
                    if (gen == fastGen) { fastPk = null; syncFast(); }
                } }, 1500);
            }
        }).start();
    }

    /** Jalur berkas: daemon `api` menulis fs (+ paket yang diukur) ke folder data aplikasi; dibaca tanpa proses su.
     *  true = jalur ini melayani sampai dihentikan; false = tidak tersedia, pakai stream lama. */
    private boolean apiFast(final int gen, String pk) {
        final String ask = (pk != null && pk.matches("[A-Za-z0-9._]+")) ? pk : "";
        long t0 = System.currentTimeMillis(), lastGood = 0, seen = 0, lastWant = 0;
        String lastLine = "";
        try {
            Api.kick();
            while (gen == fastGen) {
                long now = System.currentTimeMillis();
                if (now - lastWant >= 1000) { Api.want(ctx, ask); lastWant = now; }   // daemon menganggap permintaan hidup 6 dtk; 1x/dtk cukup
                Api.Snap s = Api.read(ctx, "fs", 2500);
                boolean ok = s != null && s.line.startsWith("FS|") && (ask.length() == 0 || ask.equals(s.pkg));
                if (ok) {
                    lastGood = now;
                    if (s.mtime != seen || !s.line.equals(lastLine)) {   // mtime bisa beresolusi 1 dtk: isi yang berubah juga dihitung
                        seen = s.mtime;
                        lastLine = s.line;
                        final String line = s.line;
                        ui.post(new Runnable() { @Override public void run() {
                            if (gen != fastGen) return;
                            try {
                                WebView w = panel;
                                if (w != null) w.evaluateJavascript("window.SP_FS&&window.SP_FS(" + JSONObject.quote(line) + ")", null);
                                FpsChip ch = chip;
                                if (ch != null) ch.setData(line);
                            } catch (Throwable ignored) { }
                        } });
                    }
                } else if (now - (lastGood > 0 ? lastGood : t0) > (lastGood > 0 ? 4000 : 6000)) {
                    return false;
                }
                Thread.sleep(300);
            }
            return true;
        } catch (InterruptedException e) {
            return true;
        } catch (Throwable t) {
            return false;
        }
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
            else if (a[0].equals("rec") && a.length > 4 && a[1].equals("scfg")) { k = "REC"; v = "REC|" + a[2] + "|" + a[3] + "|" + a[4]; }
            else if (a[0].equals("color") && a.length > 1) {
                k = "COLOR";
                v = a[1].equals("set") && a.length > 8 ? "COLOR|" + a[2] + "|" + a[3] + "|" + a[4] + "|" + a[5] + "|" + a[6] + "|" + a[7] + "|" + a[8]
                        : "COLOR|100|100|100|100|100|100|0";   // color reset
            }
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
            // feat/refresh: panggil fungsi yang sudah dimuat di shell hidup (jatuh sendiri ke `sh ultrapower` bila belum termuat).
            // mode & ramc tetap proses `sh` baru (mode berat + dipantau; ramc berjalan di latar sebagai proses sendiri).
            String line = (c.startsWith("feat ") || c.startsWith("refresh ") || c.startsWith("rec ") || c.startsWith("color ")) ? Root.fast(c)
                    : Root.BIN + " " + c + " </dev/null >/dev/null 2>&1" + (c.equals("ramc") ? " &" : "");
            boolean ok = (slow ? shMode : sh).send(line);
            if (ok) patchCache(c);
            reply(id, ok ? "OK" : "ERR|root tidak bisa dihubungi");
        }
        @JavascriptInterface public String fovGet() { return fovJson(); }
        @JavascriptInterface public void fovSet(final boolean on, final int style, final int size, final int mask, final boolean lock) {
            ctx.getSharedPreferences(PREF, 0).edit().putBoolean("fov_on", on)
                    .putInt("fov_style", Math.max(0, Math.min(1, style))).putInt("fov_size", Math.max(0, Math.min(2, size)))
                    .putInt("fov_mask", Math.max(1, Math.min(31, mask))).putBoolean("fov_lock", lock).apply();
            ui.post(new Runnable() { @Override public void run() { updateChip(true); syncFast(); } });
        }
        // ---- Floating windows app (daftar putih maks 10) ----
        @JavascriptInterface public String fwList() { return fwJson(fwGet()); }
        @JavascriptInterface public String fwApps() {
            try {
                android.content.pm.PackageManager pm = ctx.getPackageManager();
                android.content.Intent it = new android.content.Intent(android.content.Intent.ACTION_MAIN).addCategory(android.content.Intent.CATEGORY_LAUNCHER);
                java.util.TreeMap<String, String> m = new java.util.TreeMap<String, String>();
                for (android.content.pm.ResolveInfo r : pm.queryIntentActivities(it, 0)) {
                    String p = r.activityInfo.packageName;
                    if (p.equals(ctx.getPackageName())) continue;
                    m.put(String.valueOf(r.loadLabel(pm)).toLowerCase(java.util.Locale.ROOT) + "|" + p, p);
                }
                java.util.ArrayList<String> ps = new java.util.ArrayList<String>(m.values());
                return fwJson(ps);
            } catch (Throwable t) { return "[]"; }
        }
        @JavascriptInterface public String fwAdd(String p) {
            java.util.ArrayList<String> l = fwGet();
            if (p != null && p.matches("[A-Za-z0-9._]+") && !l.contains(p) && l.size() < 10) { l.add(p); fwPut(l); }
            return fwJson(l);
        }
        @JavascriptInterface public String fwDel(String p) {
            java.util.ArrayList<String> l = fwGet();
            l.remove(p); fwPut(l);
            return fwJson(l);
        }
        /** Buka app sebagai jendela mengambang (freeform). Butuh ROM yang mendukung windowingMode 5. */
        @JavascriptInterface public void fwOpen(final String p) {
            if (p == null || !p.matches("[A-Za-z0-9._]+")) return;
            try {
                android.content.Intent li = ctx.getPackageManager().getLaunchIntentForPackage(p);
                if (li == null || li.getComponent() == null) return;
                final String c = li.getComponent().flattenToShortString();
                ui.post(new Runnable() { @Override public void run() { try { fwLaunch(p, c); } catch (Throwable ignored) { } } });
            } catch (Throwable ignored) { }
        }
        /** Screenshot: panel menutup dulu (animasi), baru ambil layar. */
        @JavascriptInterface public void shot() {
            ui.postDelayed(new Runnable() { @Override public void run() { try { shotNow(); } catch (Throwable ignored) { } } }, 900);
        }
        // ---- macro sentuhan
        @JavascriptInterface public String macroCfgGet() {
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            return "{\"loops\":" + sp.getInt("mc_loops", 1) + ",\"speed\":" + sp.getInt("mc_speed", 100) + ",\"gap\":" + sp.getInt("mc_gap", 300) + "}";
        }
        @JavascriptInterface public void macroCfgSet(int loops, int speed, int gap) {
            ctx.getSharedPreferences(PREF, 0).edit()
                    .putInt("mc_loops", Math.max(0, Math.min(9999, loops)))
                    .putInt("mc_speed", Math.max(25, Math.min(400, speed)))
                    .putInt("mc_gap", Math.max(0, Math.min(60000, gap))).apply();
        }
        @JavascriptInterface public void macroRec() { ui.post(new Runnable() { @Override public void run() { try { macroRecNow(); } catch (Throwable ignored) { } } }); }
        @JavascriptInterface public void macroStop() { ui.post(new Runnable() { @Override public void run() { try { macroStopNow(); } catch (Throwable ignored) { } } }); }
        @JavascriptInterface public void macroPlay(final String name, final int speed, final int loops, final int gap) {
            ui.post(new Runnable() { @Override public void run() { try { macroPlayNow(name, speed, loops, gap); } catch (Throwable ignored) { } } });
        }
        @JavascriptInterface public void macroDel(final String name) { macroDelNow(name); }
        /** Tombol mengambang makro: {"r","p","t","x","y","cps","hold","mode","mac"} */
        @JavascriptInterface public String padGet() {
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            return "{\"r\":" + sp.getInt("pad_r", 0) + ",\"p\":" + sp.getInt("pad_p", 0) + ",\"t\":" + sp.getInt("pad_t", 0)
                    + ",\"x\":" + sp.getInt("tap_x", 500) + ",\"y\":" + sp.getInt("tap_y", 500) + ",\"cps\":" + sp.getInt("tap_cps", 10)
                    + ",\"hold\":" + sp.getInt("tap_hold", 30) + ",\"mode\":" + sp.getInt("tap_mode", 0)
                    + ",\"mac\":\"" + padMacroName() + "\"}";
        }
        @JavascriptInterface public void padSet(final String k, final int v) {
            if (k == null || !k.matches("pad_r|pad_p|pad_t|tap_x|tap_y|tap_cps|tap_hold|tap_mode")) return;
            int lo = 0, hi = 1;
            if (k.equals("tap_x") || k.equals("tap_y")) { lo = 0; hi = 1000; }
            else if (k.equals("tap_cps")) { lo = 1; hi = 40; }
            else if (k.equals("tap_hold")) { lo = 10; hi = 500; }
            ctx.getSharedPreferences(PREF, 0).edit().putInt(k, Math.max(lo, Math.min(hi, v))).apply();
            refresh();
        }
        @JavascriptInterface public void padMac(String name) {
            if (name == null || !name.matches("[A-Za-z0-9_-]{1,24}")) return;
            ctx.getSharedPreferences(PREF, 0).edit().putString("pad_mac", name).apply();
        }
        @JavascriptInterface public void padTapTest() { ui.post(new Runnable() { @Override public void run() { try { if ("0".equals(macroSt)) tapStart(); else macroStopNow(); } catch (Throwable ignored) { } } }); }
        /** Ikon aplikasi (PNG 48px, base64) untuk rail & daftar pilih. */
        @JavascriptInterface public String fwIcon(String p) {
            if (p == null || !p.matches("[A-Za-z0-9._]+")) return "";
            try {
                String hit = fwIcons.get(p);
                if (hit != null) return hit;
                android.graphics.drawable.Drawable d = ctx.getPackageManager().getApplicationIcon(p);
                int sz = dp(40);
                android.graphics.Bitmap b = android.graphics.Bitmap.createBitmap(sz, sz, android.graphics.Bitmap.Config.ARGB_8888);
                Canvas cv = new Canvas(b);
                d.setBounds(0, 0, sz, sz);
                d.draw(cv);
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                b.compress(android.graphics.Bitmap.CompressFormat.PNG, 90, bo);
                String r = "data:image/png;base64," + android.util.Base64.encodeToString(bo.toByteArray(), android.util.Base64.NO_WRAP);
                fwIcons.put(p, r);
                return r;
            } catch (Throwable t) { return ""; }
        }
        /** Mulai/berhenti rekam layar untuk game yang sedang di depan. */
        @JavascriptInterface public void scrToggle() { scrToggleNow(); }
        /** Gagang geser: {"side","len","sens"}; len/sens 0..100 (50 = bawaan). */
        @JavascriptInterface public String edgeGet() { return edgeJson(ctx); }
        @JavascriptInterface public void edgeSet(int side, int len, int sens) { setEdge(ctx, side, len, sens); }
        /** Gagang kembali ke tengah (posisi naik/turun). */
        @JavascriptInterface public void edgeCenter() { ctx.getSharedPreferences(PREF, 0).edit().putInt("edge_y", 500).apply(); refresh(); }
        @JavascriptInterface public void fovReset() {
            ctx.getSharedPreferences(PREF, 0).edit().putInt("fov_fx", 500).putInt("fov_fy", 0).apply();
            ui.post(new Runnable() { @Override public void run() { updateChip(true); } });
        }
        @JavascriptInterface public void close() {
            ui.post(new Runnable() { @Override public void run() { closePanel(); update(); } });
        }
        @JavascriptInterface public void bright(final int v) {
            final int n = Math.max(1, Math.min(255, v));
            // langsung dari dalam proses (tanpa spawn shell) = tanpa delay; shell hanya cadangan bila izin belum ada
            if (brOk) {
                try {
                    android.content.ContentResolver cr = ctx.getContentResolver();
                    if (!brModeSet) { Settings.System.putInt(cr, Settings.System.SCREEN_BRIGHTNESS_MODE, 0); brModeSet = true; }
                    Settings.System.putInt(cr, Settings.System.SCREEN_BRIGHTNESS, n);
                    return;
                } catch (Throwable t) {
                    brOk = false;
                    sh.send("appops set com.comatoze WRITE_SETTINGS allow >/dev/null 2>&1");
                }
            }
            sh.send("settings put system screen_brightness_mode 0; settings put system screen_brightness " + n);
        }
        @JavascriptInterface public void vol(final int pct) {
            ui.post(new Runnable() { @Override public void run() {
                try {
                    AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
                    int mx = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
                    am.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(mx * (float) Math.pow(Math.max(0, Math.min(100, pct)) / 100f, 1.6)), 0);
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
            "mode (perf|balance|eco)|feat (framepace|fpsrec|dnd|fpsgooff|nothermal|headsup|netboost|wifilatency) (on|off)|refresh (60|90|120)|ramc"
                    + "|rec scfg (480|720|1080) [0-9]{2,3} [0-9]{1,2}"                      // setelan rekam layar (skrip memeriksa rentangnya lagi)
                    + "|color set (-?[0-9]{1,3} ){6}-?[0-9]{1,3}|color reset");              // warna layar: saturasi R G B kontras kecerahan suhu

    private void reply(final int id, final String res) {
        ui.post(new Runnable() {
            @Override public void run() {
                WebView w = panel;
                if (w != null) w.evaluateJavascript("window.__spres&&window.__spres(" + id + "," + JSONObject.quote(res) + ")", null);
            }
        });
    }
}
