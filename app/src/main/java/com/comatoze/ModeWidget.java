package com.comatoze;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;

/** Widget layar utama: 4 tombol pilih mode. */
public class ModeWidget extends AppWidgetProvider {
    private static final int[] BTN = {R.id.wm_perf, R.id.wm_plite, R.id.wm_balance, R.id.wm_eco};

    @Override public void onUpdate(Context c, AppWidgetManager m, int[] ids) {
        RemoteViews rv = new RemoteViews(c.getPackageName(), R.layout.widget_mode);
        for (int i = 0; i < BTN.length; i++) {
            Intent in = new Intent(c, StatusService.class).setAction("MODE").putExtra("m", ModeTile.IDS[i]);
            PendingIntent pi = PendingIntent.getForegroundService(c, 40 + i, in, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            rv.setOnClickPendingIntent(BTN[i], pi);
        }
        for (int id : ids) m.updateAppWidget(id, rv);
    }
}
