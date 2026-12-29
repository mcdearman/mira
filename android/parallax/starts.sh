#!/bin/sh
# Starts Parallax over and over on an emulator, and where it does not get a window says what each
# of its threads is at.
app=dev.mira.parallax
adb root; sleep 3; adb wait-for-device
adb install "$1" || exit 1
for n in 1 2 3; do
    adb shell am force-stop "$app"
    adb shell "rm -f /data/data/$app/files/trying /data/data/$app/files/careful"
    adb logcat -c
    adb shell am start -n "$app/android.app.NativeActivity" >/dev/null
    got=
    for i in $(seq 1 15); do
        sleep 2
        adb logcat -d -s mira:V | grep -q "window now" && { got=$((i * 2)); break; }
    done
    if [ -n "$got" ]; then echo "START $n: a window within $got s"
        [ "$n" = 1 ] && { sleep 40; stuck=$(adb shell debuggerd -b "$(adb shell pidof "$app")" | sed -n '1,12p' | grep -c onDestroy); echo "START $n: later, stuck=$stuck"; }
        [ "$n" = 2 ] && { sleep 10; adb shell cmd uimode night yes; sleep 6; stuck=$(adb shell debuggerd -b "$(adb shell pidof "$app")" | sed -n '1,12p' | grep -c onDestroy); echo "START $n: turned dark, stuck=$stuck"; adb shell cmd uimode night no; }
        continue; fi
    pid=$(adb shell pidof "$app")
    echo "START $n: NO WINDOW, running as $pid"
    adb logcat -d -s mira:V | tail -n 12 | cut -c1-160
    adb shell dumpsys window windows | grep -E "mCurrentFocus|mFocusedApp|Not Responding" | head
    adb shell dumpsys activity activities | grep -E "ResumedActivity|state=" | head -n 5
    adb logcat -d -b all | grep -E "ActivityManager|ActivityTaskManager|ANR|WindowManager|dev.mira" | tail -n 25 | cut -c1-200
    adb shell debuggerd -b "$pid" | grep -vE "^$" | cut -c1-170 | head -n 16
done
exit 0
