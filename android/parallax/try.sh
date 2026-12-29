#!/bin/sh
# Puts Parallax on the phone that adb has (an emulator, in the workflow), waits until all is made and
# the game begins, walks and jumps with fingers, puts the app away and brings it back, and keeps
# pictures of the screen and what was logged. An emulator draws on the processor, a few frames in
# as many seconds. It fails if the game stopped.
#
#     android/parallax/try.sh <package.apk>
app=dev.mira.parallax
adb install "$1" || exit 1
adb logcat -c
adb logcat -s mira:V AndroidRuntime:E DEBUG:F libc:F ActivityManager:W lowmemorykiller:V >tried.log 2>&1 &
logging=$!
adb shell wm size
adb shell getprop ro.sf.lcd_density
adb shell am start -n "$app/android.app.NativeActivity"
for i in $(seq 1 80); do
    grep -q "the game begins" tried.log && break
    timeout 20 adb shell pidof "$app" >/dev/null || { echo "gone after $((i * 5)) s"; break; }
    sleep 5
done
alive() {
    if timeout 20 adb shell pidof "$app" >/dev/null; then echo "$1: still running"; else echo "$1: NOT RUNNING"; lost=1; fi
}
# How a picture looks, said in the log: its size, how bright, and how much there is to see in it.
keep() {
    timeout 60 adb exec-out screencap -p >"tried-$1.png" || echo "no picture: $1"
    convert "tried-$1.png" -colorspace Gray -format "$1: %wx%h, brightness %[fx:mean], spread %[fx:standard_deviation]\n" info: || true
    convert "tried-$1.png" -resize '12x6!' -depth 8 txt:- 2>/dev/null | sed -n 's/^\([0-9]*\),.*\(#[0-9A-F]\{6\}\).*/\1 \2/p' | awk '{ if ($1 == 0 && NR > 1) print ""; printf "%s ", $2 } END { print "" }'
}
sleep 60
alive "begun"
keep begun
# A phone on its side: the long way is across.
size=$(adb shell wm size | sed -n 's/.*: *\([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -n 1)
a=${size% *}; b=${size#* }
if [ "$a" -gt "$b" ]; then w=$a; h=$b; else w=$b; h=$a; fi
timeout 60 adb shell input swipe $((w / 6)) $((h * 3 / 4)) $((w / 6)) $((h / 3)) 15000
sleep 5
alive "walked"
keep walked
timeout 60 adb shell input swipe $((w * 3 / 4)) $((h / 3)) $((w / 2)) $((h / 3)) 4000
sleep 10
keep turned
timeout 30 adb shell input keyevent KEYCODE_HOME
sleep 5
adb shell am start -n "$app/android.app.NativeActivity"
sleep 30
alive "brought back"
keep back
timeout 20 adb shell dumpsys meminfo "$app" | grep -E "TOTAL|Graphics|Native Heap" | head -n 5
kill "$logging" 2>/dev/null
echo "--- what it said"
tail -n 150 tried.log
exit ${lost:-0}
