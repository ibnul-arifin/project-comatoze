package com.comatoze;

import android.content.Context;

/** Bahasa antarmuka native (notifikasi, widget, tile, pil). "id" (asal) atau "en"; diisi dari manager lewat bridge. */
final class Lang {
    private Lang() { }
    static boolean en(Context c) {
        try { return "en".equals(c.getSharedPreferences("swipepanel", 0).getString("lang", "id")); }
        catch (Throwable t) { return false; }
    }
    static void set(Context c, String l) {
        c.getSharedPreferences("swipepanel", 0).edit().putString("lang", "en".equals(l) ? "en" : "id").apply();
    }
    static String t(Context c, String id, String en) { return en(c) ? en : id; }
}
