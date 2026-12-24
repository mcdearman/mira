#!/bin/sh
# Tries Mira Live on the phone adb has (an emulator, in the workflow), linked to a relay on
# this machine: the relay is started, the app is told where it is and started, and an agent
# (agent.py) looks at the game through the relay and moves something in it. Pictures of the
# screen and the game's own screenshots are kept in tried/, and printed as base64 between
# markers, to be read from the log. Never fails: what it prints says how it went.
#
#     android/mira_live/try-on-emulator.sh <package.apk> <mira-relay>
apk=$1
relay=$2
name=dev.mira.live
mkdir -p tried
MIRA_RELAY_PHONE_TOKEN=phone-ci MIRA_RELAY_AGENT_TOKEN=agent-ci "$relay" --listen 0.0.0.0:7890 >tried/relay.log 2>&1 &
relaying=$!
adb install "$apk" || exit 0
# The emulator reaches this machine at 10.0.2.2.
# Through /data/local/tmp, which the app's own user can read: run-as passes no input on.
printf 'url=ws://10.0.2.2:7890/phone\ntoken=phone-ci\ndevice=Emulator\n' >tried/link.conf
adb push tried/link.conf /data/local/tmp/link.conf
adb shell chmod 644 /data/local/tmp/link.conf
adb shell run-as $name mkdir -p files
adb shell run-as $name cp /data/local/tmp/link.conf files/link.conf
echo "--- link.conf: $(adb shell run-as $name cat files/link.conf | tr '\n' ' ')"
adb logcat -c
adb logcat >tried/log.txt 2>&1 &
logging=$!
adb shell am start -n "$name/android.app.NativeActivity"
sleep 40
timeout 40 adb exec-out screencap -p >tried/1-started.png 2>/dev/null
echo "running after starting: $(timeout 20 adb shell pidof $name)"
echo "--- the agent"
timeout 300 python3 android/mira_live/agent.py http://127.0.0.1:7890/mcp agent-ci tried
sleep 2
timeout 40 adb exec-out screencap -p >tried/2-moved.png 2>/dev/null
echo "running after the agent: $(timeout 20 adb shell pidof $name)"
kill "$logging" "$relaying" 2>/dev/null
echo "--- the relay"
cat tried/relay.log
echo "--- the pictures, as base64 between markers"
for f in tried/*.png; do
    if [ -s "$f" ]; then echo "PICTURE-BEGIN $f"; base64 -w 0 "$f"; echo; echo "PICTURE-END $f"; else echo "$f: empty"; fi
done
echo "--- what it said"
grep -E " mira *:|NativeActivity|dev.mira.live|FATAL|Fatal signal|panicked|Abort message" tried/log.txt | grep -v "Downlevel\|AppsFilter" | tail -n 120
exit 0
