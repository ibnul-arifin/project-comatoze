package com.comatoze;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;

/** Widget layar utama: judul "Mode" di tengah atas, 4 tombol 3D, mode aktif berwarna aksen. */
public class ModeWidget extends AppWidgetProvider {
    private static final int[] BTN = {R.id.wm_perf, R.id.wm_plite, R.id.wm_balance, R.id.wm_eco};

    static RemoteViews build(Context c) {
        String cur = c.getSharedPreferences("tile", Context.MODE_PRIVATE).getString("mode", "");
        RemoteViews rv = new RemoteViews(c.getPackageName(), R.layout.widget_mode);
        rv.setTextViewText(R.id.wm_cur, cur.isEmpty() ? Lang.t(c, "Pilih mode", "Choose mode") : Lang.t(c, "Aktif: ", "Active: ") + ModeTile.nameOf(c, cur));
        for (int i = 0; i < BTN.length; i++) {
            boolean on = ModeTile.IDS[i].equals(cur);
            rv.setInt(BTN[i], "setBackgroundResource", on ? R.drawable.d3_on : R.drawable.d3_off);
            rv.setTextColor(BTN[i], on ? 0xFF121317 : 0xFFC9D3FF);
            Intent in = new Intent(c, StatusService.class).setAction("MODE").putExtra("m", ModeTile.IDS[i]);
            rv.setOnClickPendingIntent(BTN[i], PendingIntent.getForegroundService(c, 40 + i, in, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE));
        }
        return rv;
    }

    /** Dipanggil saat mode berubah agar widget ikut menyorot mode aktif. */
    static void refresh(Context c) {
        try {
            AppWidgetManager m = AppWidgetManager.getInstance(c);
            int[] ids = m.getAppWidgetIds(new ComponentName(c, ModeWidget.class));
            if (ids != null && ids.length > 0) m.updateAppWidget(ids, build(c));
        } catch (Throwable ignored) { }
    }

    @Override public void onUpdate(Context c, AppWidgetManager m, int[] ids) {
        m.updateAppWidget(ids, build(c));
    }
}
