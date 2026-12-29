#!/bin/sh
# Starts Parallax over and over on an emulator, and where it does not get a window says what each
# of its threads is at.
app=dev.mira.parallax
adb root; sleep 3; adb wait-for-device
adb install "$1" || exit 1
for n in 1 2 3 4 5 6 7 8 9 10 11 12; do
    adb shell am force-stop "$app"
    adb shell "rm -f /data/data/$app/files/trying /data/data/$app/files/careful"
    adb logcat -c
    adb shell am start -n "$app/android.app.NativeActivity" >/dev/null
    got=
    for i in $(seq 1 15); do
        sleep 2
        adb logcat -d -s mira:V | grep -q "window now" && { got=$((i * 2)); break; }
    done
    if [ -n "$got" ]; then echo "START $n: a window within $got s"; continue; fi
    pid=$(adb shell pidof "$app")
    echo "START $n: NO WINDOW, running as $pid"
    adb logcat -d -s mira:V | tail -n 12 | cut -c1-160
    adb shell dumpsys window windows | grep -E "mCurrentFocus|mFocusedApp|Not Responding" | head
    adb shell dumpsys activity activities | grep -E "ResumedActivity|state=" | head -n 5
    adb logcat -d -b all | grep -E "ActivityManager|ActivityTaskManager|ANR|WindowManager|dev.mira" | tail -n 25 | cut -c1-200
    adb shell debuggerd -b "$pid" | grep -vE "^$" | cut -c1-170 | head -n 330
done
exit 0
