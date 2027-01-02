#!/bin/bash
# Throwaway: a real O2 with a long disk save: where Force quit is offered, and quitting during it.
set -u
which=$1
here=$PWD/.github/mac-try
out=$PWD/out
lib=$HOME/machines
mkdir -p "$out" "$lib" "$RUNNER_TEMP/product/bin"
app=/Applications/Origami.app
CLI=$app/Contents/MacOS/origami
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
swiftc -o "$RUNNER_TEMP/drive" "$here/drive.swift" || exit 1
curl -fsSL --retry 3 -o "$HOME/o2.chd" https://origami-dist.irix.fans/irix/6.5.30/o2-uber-1ee192e6.chd
echo "1ee192e6fb32801f88a153cac7d6915ae9c3197b7b32a4aee12ffefd79ada804  $HOME/o2.chd" | shasum -a 256 -c || exit 1
curl -fsSL --retry 3 -o "$RUNNER_TEMP/pub.zip" https://github.com/irixfans/origami/releases/download/v0.13.5/origami-0.13.5-macos-universal.zip
ditto -x -k "$RUNNER_TEMP/pub.zip" /Applications
if [[ $which == fixed ]]; then
    p=$RUNNER_TEMP/product
    cp -R $app/Contents/libexec "$p/libexec"
    [[ -d $app/Contents/share ]] && cp -R $app/Contents/share "$p/share"
    for f in $app/Contents/MacOS/*; do [[ $(basename "$f") == OrigamiApp ]] || cp "$f" "$p/bin/"; done
    ORIGAMI_PRODUCT=$p APP_OUT=$app ORIGAMI_VERSION=0.13.5 apps/macos/build.sh > "$out/build.txt" 2>&1 || { tail -40 "$out/build.txt"; exit 1; }
fi
codesign -dv $app 2>&1 | grep -E 'Signature|TeamIdentifier' | tee "$out/app.txt"

texts() {  # every text in the app's windows
    limit 30 "$RUNNER_TEMP/drive" "$here/dump.txt" "$RUNNER_TEMP/dumps" 2>/dev/null
}
drive() { mkdir -p "$out/$1"; limit 300 "$RUNNER_TEMP/drive" "$here/$1.txt" "$out/$1" 2>&1 | tee -a "$out/$1/log.txt"; }
look() {  # case, name: pictures of the page and both menus, with the words
    mkdir -p "$out/$1"
    sed "s/NAME/$2/g" "$here/look.txt" > "$here/look-now.txt"
    limit 120 "$RUNNER_TEMP/drive" "$here/look-now.txt" "$out/$1" > "$out/$1/$2.txt" 2>&1
    echo "--- $1 $2"
    grep -E 'Saving the disk|Force quit|AXMenuButton|Keep Origami open|FAIL' "$out/$1/$2.txt"
}
emulator() { pgrep -f "qemu-system.*$lib/o2"; }
saving() {
    for i in $(seq 120); do [[ -f $lib/o2.chd.synctmp.chd ]] && break; sleep 2; done
    sleep 15
}
alive() { pgrep -f "serve $lib/o2 " >/dev/null; }
printf 'dump\n' > "$here/dump.txt"

"$CLI" create "$lib/o2" --product o2 --engine qemu
cp "$HOME/o2.chd" "$lib/o2.chd"
"$CLI" -m "$lib/o2" drive attach "$lib/o2.chd" --type disk --target 1

boot() {
    pkill -x OrigamiApp; sleep 3
    limit 60 open -n --stderr "$out/app.err" $app --args --machines "$lib"
    sleep 10
    drive start
    sleep 200
    { printf '\r'; sleep 4; printf 'root\r'; sleep 10; printf '\r'; sleep 3; printf 'dd if=/dev/urandom of=/var/tmp/big bs=1024k count=100; sync; ls -l /var/tmp/big\r'; sleep 60; printf 'exit\r'; sleep 3; } |
        limit 130 "$CLI" -m "$lib/o2" console 2>&1 | tr -d '\r' | tail -8 | tee "$out/console-$1.txt"
}
watch_save() {  # case
    local c=$1 start=$SECONDS after=0 n=0 seen
    mkdir -p "$out/$c"
    : > "$out/$c/timeline.txt"
    while ((SECONDS - start < 720)); do
        seen=$(texts | grep -oE 'did not power off|Saving o2.s disk[^»]*|Keep Origami open|Saving the disk|«Saving»|«Stopped»|«Running»|Powering off[^»]*' | sort -u | tr '\n' ' ')
        machine=$(alive && echo up || echo gone)
        echo "t=$((SECONDS - start))s machine=$machine app=$(pgrep -x OrigamiApp >/dev/null && echo open || echo quit) shows: $seen| $(grep -o 'folding.*%' "$lib/o2/logs/runner.log" | tail -1 | grep -o '[0-9]*%')" | tee -a "$out/$c/timeline.txt"
        ((n++ % 5 == 0)) && screencapture -x "$out/$c/at-$((SECONDS - start)).png"
        if [[ $seen == *"did not power off"* && ! -f $out/$c/alert.png ]]; then screencapture -x "$out/$c/alert.png"; fi
        if [[ $machine == gone ]]; then ((after++ >= 3)) && break; fi
        sleep 5
    done
    screencapture -x "$out/$c/end.png"
    tail -4 "$lib/o2/logs/runner.log" | cut -c1-200 > "$out/$c/runner-tail.txt"
}

c=quit-during-save
echo "=================== $c ($which)"
boot $c
drive poweroff
look $c before-the-save
saving
look $c saving
drive quit-keep
look $c after-keep
drive quit-again
watch_save $c
echo "after: machine=$(alive && echo up || echo gone) app=$(pgrep -x OrigamiApp >/dev/null && echo open || echo quit)" | tee "$out/$c/after.txt"
pkill -9 -f "$lib/o2"; sleep 5

c=save-that-stops
echo "=================== $c ($which)"
rm -f "$lib/o2.chd.synctmp.chd"
cp "$HOME/o2.chd" "$lib/o2.chd"
boot $c
drive poweroff
saving
look $c saving
echo "stopping emulator $(emulator | tr '\n' ' ')" | tee "$out/$c/stop.txt"
kill -STOP $(emulator)
for i in $(seq 60); do texts | grep -q 'did not power off' && break; sleep 5; done
echo "waited about $((i * 5))s" | tee -a "$out/$c/stop.txt"
drive stalled
look $c after-the-question
kill -CONT $(emulator)
pkill -9 -f "$lib/o2"
exit 0
