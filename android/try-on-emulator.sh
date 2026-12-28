#!/bin/sh
# Puts a package on the phone that adb has (an emulator, in the workflow), starts it, leaves
# it a while, and keeps what it logged and what was on the screen. It never fails and never
# waits long: an emulator draws on the processor, and can be too slow to answer.
#
#     android/try-on-emulator.sh <package.apk> <its name, as dev.mira.taillights> [play]
#
# With `play`, it then taps the left of the screen (a game's start), swipes right and down
# twice, and keeps the screen again (tried-played.png): a game played a little by touch.
apk=$1
name=$2
play=$3
adb install "$apk" || exit 0
adb logcat -c
# Everything logged from now on, kept as it comes, so that a phone that stops answering
# has still said what it said.
adb logcat >tried-log.txt 2>&1 &
logging=$!
adb shell am start -n "$name/android.app.NativeActivity"
sleep 45
timeout 20 adb shell pidof "$name" >tried-alive.txt 2>&1 || echo "not running, or the phone did not answer" >tried-alive.txt
timeout 40 adb exec-out screencap -p >tried-screen.png 2>/dev/null || echo "no picture: the phone did not answer in time"
if [ "$play" = play ]; then
    # The screen's size, as `Physical size: 1080x1920`.
    size=$(timeout 20 adb shell wm size | sed -n 's/.*: *\([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -n 1)
    w=${size% *}; h=${size#* }
    if [ -n "$w" ] && [ -n "$h" ]; then
        timeout 20 adb shell input tap $((w / 4)) $((h / 2))
        sleep 5
        for way in "$((w / 2)) $((h / 2)) $((w * 4 / 5)) $((h / 2))" "$((w / 2)) $((h / 2)) $((w / 2)) $((h * 4 / 5))" \
                   "$((w / 2)) $((h / 2)) $((w * 4 / 5)) $((h / 2))" "$((w / 2)) $((h / 2)) $((w / 2)) $((h * 4 / 5))"; do
            timeout 20 adb shell input swipe $way 150
            sleep 3
        done
        timeout 40 adb exec-out screencap -p >tried-played.png 2>/dev/null || echo "no picture after playing"
        # The picture in the log too, as text between two marks, for where the run's files
        # can't be fetched.
        if [ -s tried-played.png ]; then
            echo "--- picture after playing (base64 PNG)"
            base64 -w 0 tried-played.png
            echo
            echo "--- end of picture"
        fi
        timeout 20 adb shell pidof "$name" >>tried-alive.txt 2>&1 || echo "not running after playing" >>tried-alive.txt
    fi
fi
kill "$logging" 2>/dev/null
echo "--- still running?"
cat tried-alive.txt
echo "--- what it said"
grep -E " mira *:|FATAL|dlopen failed|Abort message" tried-log.txt | tail -n 120
exit 0