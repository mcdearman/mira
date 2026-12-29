#!/bin/sh
# Puts Parallax on the phone that adb has (an emulator, in the workflow), waits until all is made and
# the game begins, walks and jumps with fingers, puts the app away and brings it back, and keeps
# pictures of the screen and what was logged. An emulator draws on the processor, a few frames in
# as many seconds, and Android may ask whether to wait for so slow an app. It fails if the game stopped.
#
#     android/parallax/try.sh <package.apk>
app=dev.mira.parallax
adb install "$1" || exit 1
adb logcat -c
adb logcat -s mira:V AndroidRuntime:E DEBUG:F libc:F >tried.log 2>&1 &
logging=$!
adb shell wm size
adb shell getprop ro.sf.lcd_density
adb shell am start -n "$app/android.app.NativeActivity"
for i in $(seq 1 80); do
    sleep 5
    grep -q "the game begins" tried.log && break
done
alive() {
    if is=$(timeout 20 adb shell pidof "$app"); then echo "$1: still running, as $is"; else echo "$1: NOT RUNNING"; lost=1; fi
    # Begun again by Android it runs too, and what it was at is lost.
    if [ -n "$2" ] && [ "$is" != "$2" ]; then echo "$1: NOT THE ONE THAT BEGAN, $2"; lost=1; fi
}
# While the shaders are made no frame is, and on a slow machine that is longer than Android waits
# before it asks. It is told to wait, as whoever has the phone would.
asked() {
    timeout 30 adb shell dumpsys window windows | grep -q "Application Not Responding" || return 0
    echo "Android asks whether to wait"
    timeout 60 adb shell uiautomator dump /sdcard/asked.xml >/dev/null
    at=$(adb shell cat /sdcard/asked.xml | tr '>' '\n' | sed -n 's/.*text="Wait".*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | head -n 1)
    [ -n "$at" ] || { echo "nothing there says to wait"; return 0; }
    set -- $at
    adb shell input tap $((($1 + $3) / 2)) $((($2 + $4) / 2))
    sleep 5
}
keep() {
    timeout 60 adb exec-out screencap -p >"tried-$1.png" || echo "no picture: $1"
    echo "--- $1"
    python3 "$(dirname "$0")/look.py" "tried-$1.png"
}
grep -q "the game begins" tried.log || { echo "IT NEVER BEGAN"; lost=1; }
sleep 60
asked
alive "begun"
first=$is
keep begun
# A phone on its side: the long way is across.
size=$(adb shell wm size | sed -n 's/.*: *\([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -n 1)
a=${size% *}; b=${size#* }
if [ "$a" -gt "$b" ]; then w=$a; h=$b; else w=$b; h=$a; fi
timeout 60 adb shell input swipe $((w / 6)) $((h * 3 / 4)) $((w / 6)) $((h / 2)) 4000
sleep 5
asked
alive "walked" "$first"
keep walked
timeout 60 adb shell input swipe $((w * 3 / 4)) $((h / 3)) $((w / 2)) $((h / 3)) 4000
sleep 10
keep turned
# A phone that turns dark, as in the evening, is no reason to stand still: it hears it is put away.
timeout 20 adb shell cmd uimode night yes
sleep 5
timeout 30 adb shell input keyevent KEYCODE_HOME
sleep 5
adb shell am start -n "$app/android.app.NativeActivity"
sleep 30
asked
alive "brought back" "$first"
grep -q "the window is back" tried.log || { echo "IT STANDS STILL"; lost=1; }
keep back
# And that it says why, where it stopped as it was starting: it is asked to, and begun again.
adb shell am force-stop "$app"
adb shell "run-as $app sh -c 'touch files/fail'"
adb shell am start -n "$app/android.app.NativeActivity"
for i in $(seq 1 50); do
    sleep 5
    adb shell "run-as $app ls files" | grep -q fail || break
done
sleep 10
timeout 20 adb shell pidof "$app" && { echo "asked to fail, and did not"; lost=1; }
adb shell am start -n "$app/android.app.NativeActivity"
sleep 12
echo "--- on top, after a crash"
timeout 20 adb shell dumpsys activity activities | grep -E "topResumedActivity|ResumedActivity" | head -n 3
keep report
adb shell "run-as $app ls -l files"
grep -E "a report of|did not begin|could not be shown" tried.log || { echo "NO REPORT"; lost=1; }
timeout 30 adb shell input keyevent KEYCODE_BACK
for i in $(seq 1 50); do
    sleep 5
    [ "$(grep -c "the game begins" tried.log)" -ge 3 ] && break
done
sleep 30
alive "after the report"
keep careful
timeout 20 adb shell dumpsys meminfo "$app" | grep -E "TOTAL|Graphics|Native Heap" | head -n 5
kill "$logging" 2>/dev/null
echo "--- what it said"
tail -n 150 tried.log
exit ${lost:-0}
