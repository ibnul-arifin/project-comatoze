#!/system/bin/sh
MODDIR=${0%/*}
DIR=/data/adb/ultrapower

# penanda "modul aktif" yang boleh dibaca aplikasi tanpa root (hilang sendiri bila modul dimatikan/dihapus + reboot)
resetprop -n debug.comatoze.module "$(sed -n 's/^versionCode=//p' $MODDIR/module.prop)"

mkdir -p $DIR 2>/dev/null
bn=$(cat $DIR/boot_try 2>/dev/null); bn=$(( ${bn:-0} + 1 )); echo $bn > $DIR/boot_try
if [ $bn -ge 3 ]; then
  rm -rf $MODDIR/zygisk
  : > $DIR/skip
  echo "$(date '+%F %T') bootloop terdeteksi: zygisk dihapus dan modul dinonaktifkan (file skip)" >> $DIR/bootguard.log
  echo 0 > $DIR/boot_try
fi
off=0
[ -f $DIR/config ] && grep -q '^THERMAL=off' $DIR/config && [ ! -f $DIR/skip ] && off=1

rm -f $DIR/spoofg $DIR/spoofg.orig
[ -f $DIR/spoof_apps ] && sed -i 's/^\([^|]*|gt50p|INFINIX|\)X6891|/\1Infinix X6891|/;s/^\([^|]*|gt30p|INFINIX|\)X6873|/\1Infinix X6873|/' $DIR/spoof_apps

if [ -f $DIR/config ] && grep -q '^SPOOF' $DIR/config; then
  grep -v '^SPOOF' $DIR/config > $DIR/config.t && mv $DIR/config.t $DIR/config
fi
rm -f $DIR/spoof_orig

rm -f $DIR/f_nobootanim $DIR/ban.zip   # fitur boot animasi sudah dihapus

# Bersihkan sisa boot animasi kustom dari versi lama (berkas overlay modul) supaya animasi bawaan ROM yang dipakai.
BAN_CAND="system/media/bootanimation.zip product/media/bootanimation.zip product/media/bootanimation-dark.zip vendor/media/bootanimation.zip system_ext/media/bootanimation.zip odm/media/bootanimation.zip"
for _t in $BAN_CAND; do case $_t in system/*) rm -f $MODDIR/$_t;; *) rm -f $MODDIR/system/$_t;; esac; done
rm -f $MODDIR/ban_apex.zip $DIR/ban_apex.state

EP=$DIR/early_props   # nilai ASLI properti sebelum ditimpa; dipakai `thermal on` untuk memulihkan
if [ $off = 1 ] && [ -f $MODDIR/thermal_props.list ]; then
  mkdir -p $DIR; : > $EP
  while IFS= read -r kv; do
    case "$kv" in ''|\#*) continue;; esac
    pn=${kv%%=*}
    echo "$pn|$(getprop $pn)" >> $EP
    resetprop -n "$pn" "${kv#*=}"
  done < $MODDIR/thermal_props.list
else
  rm -f $EP
fi

if [ -f $MODDIR/thermal_overlay.list ]; then
  while IFS= read -r f; do
    case "$f" in ''|/*|*..*) continue;; esac
    rm -f "$MODDIR/$f"
  done < $MODDIR/thermal_overlay.list
  [ -d $MODDIR/system/vendor ] && find $MODDIR/system/vendor -depth -type d -empty -exec rmdir {} \; 2>/dev/null
  [ -d $MODDIR/system/etc ] && find $MODDIR/system/etc -depth -type d -empty -exec rmdir {} \; 2>/dev/null
fi
exit 0
