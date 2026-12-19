package com.comatoze;

import android.app.AlertDialog;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;

/** Tombol "Mode" di Control Center: ketuk untuk memilih Performa / Performa Lite / Seimbang / Eco. */
public class ModeTile extends TileService {
    static final String[] IDS = {"perf", "plite", "balance", "eco"};
    static final String[] NAMES = {"Performa", "Performa Lite", "Seimbang", "Eco"};

    static String nameOf(String id) {
        for (int i = 0; i < IDS.length; i++) if (IDS[i].equals(id)) return NAMES[i];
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
            if (android.os.Build.VERSION.SDK_INT >= 29) t.setSubtitle(m.isEmpty() ? "Pilih mode" : nameOf(m));
            t.setState(Tile.STATE_ACTIVE);
            t.updateTile();
        } catch (Throwable ignored) { }
    }

    @Override public void onStartListening() { refresh(); }
    @Override public void onTileAdded() { refresh(); }

    @Override public void onClick() {
        try {
            AlertDialog.Builder b = new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert);
            b.setTitle("Mode Comatoze");
            b.setItems(NAMES, new DialogInterface.OnClickListener() {
                @Override public void onClick(DialogInterface d, int which) { apply(ModeTile.this, IDS[which]); refresh(); }
            });
            showDialog(b.create());
        } catch (Throwable ignored) { }
    }
}
