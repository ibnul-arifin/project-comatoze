package com.comatoze;

import android.content.Context;
import android.content.Intent;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;

/** Tombol "Mode" di Control Center: ketuk untuk memilih Performa / Performa Lite / Seimbang / Eco. */
public class ModeTile extends TileService {
    static final String[] IDS = {"perf", "plite", "balance", "eco"};
    static final String[] NAMES = {"Performa", "Performa Lite", "Seimbang", "Eco"};

    static String nameOf(String id) { return nameOf(null, id); }
    static String nameOf(Context c, String id) {
        boolean en = c != null && Lang.en(c);
        for (int i = 0; i < IDS.length; i++) if (IDS[i].equals(id)) {
            if (en) return new String[]{"Performance", "Performance Lite", "Balanced", "Eco"}[i];
            return NAMES[i];
        }
        return "Mode";
    }

    static void apply(Context c, String id) {
        try {
            c.getSharedPreferences("tile", MODE_PRIVATE).edit().putString("mode", id).apply();
            Intent i = new Intent(c, StatusService.class).setAction("MODE").putExtra("m", id);
            c.startForegroundService(i);
        } catch (Throwable ignored) { }
    }

    private void refresh() {
        try {
            Tile t = getQsTile();
            if (t == null) return;
            String m = getSharedPreferences("tile", MODE_PRIVATE).getString("mode", "");
            t.setLabel("Mode");
            if (android.os.Build.VERSION.SDK_INT >= 29) t.setSubtitle(m.isEmpty() ? Lang.t(this, "Pilih mode", "Choose mode") : nameOf(this, m));
            t.setState(Tile.STATE_ACTIVE);
            t.updateTile();
        } catch (Throwable ignored) { }
    }

    @Override public void onStartListening() { refresh(); }
    @Override public void onTileAdded() { refresh(); }

    private int dp(int v) { return Math.round(v * getResources().getDisplayMetrics().density); }

    @Override public void onClick() {
        try {
            final android.app.Dialog dlg = new android.app.Dialog(this, android.R.style.Theme_DeviceDefault_Dialog_NoActionBar);
            String cur = getSharedPreferences("tile", MODE_PRIVATE).getString("mode", "");
            android.widget.LinearLayout root = new android.widget.LinearLayout(this);
            root.setOrientation(android.widget.LinearLayout.VERTICAL);
            root.setPadding(dp(18), dp(16), dp(18), dp(18));
            android.graphics.drawable.GradientDrawable bg = new android.graphics.drawable.GradientDrawable();
            bg.setColor(0xF2121317); bg.setCornerRadius(dp(28)); bg.setStroke(dp(1), 0x33A6B7FF);
            root.setBackground(bg);

            android.widget.TextView t = new android.widget.TextView(this);
            t.setText("Mode"); t.setTextColor(0xFFE6E8F2); t.setTextSize(18); t.setTypeface(null, android.graphics.Typeface.BOLD);
            t.setGravity(android.view.Gravity.CENTER);
            root.addView(t, new android.widget.LinearLayout.LayoutParams(-1, -2));
            android.widget.TextView sub = new android.widget.TextView(this);
            sub.setText(cur.isEmpty() ? Lang.t(this, "Pilih mode", "Choose mode") : Lang.t(this, "Aktif: ", "Active: ") + nameOf(this, cur)); sub.setTextColor(0xFFA6B7FF); sub.setTextSize(12);
            sub.setGravity(android.view.Gravity.CENTER);
            android.widget.LinearLayout.LayoutParams sp = new android.widget.LinearLayout.LayoutParams(-1, -2);
            sp.bottomMargin = dp(12);
            root.addView(sub, sp);

            for (int i = 0; i < IDS.length; i++) {
                final String id = IDS[i];
                boolean on = id.equals(cur);
                android.widget.TextView b = new android.widget.TextView(this);
                b.setText(NAMES[i]); b.setGravity(android.view.Gravity.CENTER); b.setTextSize(14); b.setTypeface(null, android.graphics.Typeface.BOLD);
                b.setTextColor(on ? 0xFF121317 : 0xFFC9D3FF);
                b.setBackgroundResource(on ? R.drawable.d3_on : R.drawable.d3_off);
                android.widget.LinearLayout.LayoutParams lp = new android.widget.LinearLayout.LayoutParams(-1, dp(52));
                lp.topMargin = dp(4);
                root.addView(b, lp);
                b.setOnClickListener(new android.view.View.OnClickListener() {
                    @Override public void onClick(android.view.View v) { apply(ModeTile.this, id); dlg.dismiss(); refresh(); ModeWidget.refresh(ModeTile.this); }
                });
            }
            dlg.setContentView(root);
            android.view.Window w = dlg.getWindow();
            if (w != null) {
                w.setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(0));
                w.setLayout(dp(300), -2);
                try { if (android.os.Build.VERSION.SDK_INT >= 31) { w.addFlags(android.view.WindowManager.LayoutParams.FLAG_BLUR_BEHIND); android.view.WindowManager.LayoutParams wa = w.getAttributes(); wa.setBlurBehindRadius(30); w.setAttributes(wa); } } catch (Throwable ignored) { }
            }
            showDialog(dlg);
        } catch (Throwable ignored) { }
    }
}
