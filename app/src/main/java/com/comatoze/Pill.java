package com.comatoze;

import android.content.Context;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.TextView;
import android.widget.Toast;

/** Pil notifikasi tebal di bawah-tengah (jendela overlay): "Applying …" lalu "Applied …". Dipakai notifikasi, widget, tile. */
final class Pill {
    private Pill() { }
    private static final Handler H = new Handler(Looper.getMainLooper());
    private static TextView cur;
    private static WindowManager curWm;
    private static final Runnable RM = new Runnable() {
        @Override public void run() { remove(); }
    };

    private static void remove() {
        try { if (cur != null && curWm != null) curWm.removeView(cur); } catch (Throwable ignored) { }
        cur = null; curWm = null;
    }

    static void show(final Context c, final String text, final long ms) {
        H.post(new Runnable() {
            @Override public void run() {
                try {
                    Context a = c.getApplicationContext();
                    if (!SwipePanel.canDraw(a)) { Toast.makeText(a, text, Toast.LENGTH_SHORT).show(); return; }
                    float d = a.getResources().getDisplayMetrics().density;
                    if (cur == null) {
                        TextView t = new TextView(a);
                        t.setTextColor(0xFFE9ECFF);
                        t.setTextSize(13f);
                        t.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
                        t.setSingleLine(true);
                        t.setGravity(Gravity.CENTER);
                        t.setPadding((int) (18 * d), (int) (10 * d), (int) (18 * d), (int) (10 * d));
                        GradientDrawable g = new GradientDrawable();
                        g.setColor(0xF2262A3D);
                        g.setCornerRadius(999 * d);
                        g.setStroke((int) Math.max(1, d), 0x33A6B7FF);
                        t.setBackground(g);
                        t.setElevation(8 * d);
                        WindowManager wm = (WindowManager) a.getSystemService(Context.WINDOW_SERVICE);
                        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                                WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
                                android.os.Build.VERSION.SDK_INT >= 26 ? WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY : WindowManager.LayoutParams.TYPE_PHONE,
                                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                                        | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                                PixelFormat.TRANSLUCENT);
                        lp.gravity = Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL;
                        lp.y = (int) (64 * d);
                        wm.addView(t, lp);
                        cur = t; curWm = wm;
                    }
                    cur.setText(text);
                    cur.setVisibility(View.VISIBLE);
                    H.removeCallbacks(RM);
                    H.postDelayed(RM, ms);
                } catch (Throwable ignored) { }
            }
        });
    }
}
