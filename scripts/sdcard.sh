#!/bin/sh
# Builds target/flyback.img, an SD card image: firmware, config.txt, the kernel, the apps that aren't in it, three text adventures, free games for the Vectrex, Rogue and a C compiler, the licenses and folders for games, music and pictures on one FAT32 partition.
# The film is in it if scripts/film-data.sh has fetched its data before, and then its package for other cards is made, too: target/showcase.zip.
# HDMI=1 uses the HDMI port away from USB-C (default 0, next to it). START=480i60 or another mode: what the receiver shows after
# power on, which fixes its output, too. Without it an adapter for a CRT means 576i50, and none 480p60 over HDMI.
# Needs curl, python, mtools, dosfstools and sfdisk, and for the compiler git, gcc and qemu-aarch64; no root.
set -eu
cd "$(dirname "$0")/.."
version=1.20260915 # tag of github.com/raspberrypi/firmware, files checked against boot/firmware.sha256
firmware=target/firmware/$version
# A commit of github.com/RPi-Distro/bluez-firmware: what the Bluetooth chip needs from its maker, and the licence of that. Checked against boot/bluetooth.sha256.
radio_version=924fde7d1f0613d796e4512ac44ac33e4b91c4e3
radio=target/firmware/bluetooth-$radio_version
# A commit of github.com/RPi-Distro/firmware-nonfree: what the same chip needs for Wi-Fi, under the same licence. Checked against boot/wifi.sha256.
wifi_version=c91cd2804cf7463aab913e7247c176049f16bbd6
wifi=target/firmware/wifi-$wifi_version
image=target/flyback.img
sectors=196608 # 96 MiB
start=2048
config=target/config.txt
mkdir -p target

case ${HDMI:=0} in
    0) cp boot/config.txt $config ;;
    1) sed '/^hdmi_/{s/:0=/:x=/;s/:1=/:0=/;s/:x=/:1=/}' boot/config.txt > $config ;;
    *) echo "HDMI must be 0 or 1" >&2; exit 1 ;;
esac
case ${START:=} in
    '') ;;
    480p60|576p50|720p50|720p60|240p60|288p50|480i60|576i50|240p60-256|288p50-256|240p60-320|288p50-320|240p60-384) echo "# start $START" >> $config ;;
    *) echo "no mode $START" >&2; exit 1 ;;
esac
scripts/stories.sh
# The apps first: the kernel knows those as Flyback's own that are there when it is built.
apps=$(scripts/apps.sh shipped)
if (cd target/film 2>/dev/null && sha256sum --quiet --status -c ../../tools/scene/film/data.sha256 2>/dev/null); then
    notice=target/film/LICENSE-FluidR3.txt
    scripts/showcase.sh target/film/meridian.bin $notice
    apps="$apps meridian"
else
    notice=
    rm -f target/showcase.zip
    echo "without the film: scripts/film-data.sh fetches its data"
fi
scripts/build.sh
# Rogue and a C compiler, for the shell.
scripts/programs-c.sh
mkdir -p "$radio"
while read -r _ file; do
    [ -f "$radio/$file" ] ||
        curl -fsSL -o "$radio/$file" "https://raw.githubusercontent.com/RPi-Distro/bluez-firmware/$radio_version/debian/firmware/broadcom/$file"
done < boot/bluetooth.sha256
(cd "$radio" && sha256sum --quiet -c ../../../boot/bluetooth.sha256)
mkdir -p "$wifi/brcm" "$wifi/cypress"
while read -r _ file; do
    [ -f "$wifi/$file" ] ||
        curl -fsSL -o "$wifi/$file" "https://raw.githubusercontent.com/RPi-Distro/firmware-nonfree/$wifi_version/debian/config/brcm80211/$file"
done < boot/wifi.sha256
(cd "$wifi" && sha256sum --quiet -c ../../../boot/wifi.sha256)
mkdir -p "$firmware"
while read -r _ file; do
    [ -f "$firmware/$file" ] ||
        curl -fsSL -o "$firmware/$file" "https://raw.githubusercontent.com/raspberrypi/firmware/$version/boot/$file"
done < boot/firmware.sha256
(cd "$firmware" && sha256sum --quiet -c ../../../boot/firmware.sha256)

rm -f "$image"
truncate -s $((sectors * 512)) "$image"
echo "start=$start, type=c, bootable" | sfdisk --quiet --label dos "$image"
# The first start may give the files the whole card (crates/grow). Whoever writes this image to a card has nothing else on it.
printf 'luneo-beam: fresh card, may grow' | dd of="$image" bs=1 seek=256 conv=notrunc status=none
mkfs.fat -F 32 -s 1 -n FLYBACK --offset $start "$image" $(((sectors - start) / 2)) > /dev/null
files=$(ls -d "$firmware"/* | grep -v LICENCE)
mcopy -i "$image@@$((start * 512))" $files $config "${FLYBACK_UPDATE_PUB:-boot/update.pub}" target/kernel8.img ::
mcopy -s -i "$image@@$((start * 512))" boot/card/* ::
mcopy -i "$image@@$((start * 512))" target/stories/games/*.z3 ::/games/story/
mmd -i "$image@@$((start * 512))" ::/apps ::/system ::/system/ssh ::/system/firmware ::/system/licenses
mcopy -i "$image@@$((start * 512))" "$radio"/* "$wifi"/*/* ::/system/firmware/
mcopy -s -D s -i "$image@@$((start * 512))" target/programs/home ::/
for app in $apps; do
    mcopy -i "$image@@$((start * 512))" "target/apps/$app.app" ::/apps/
done
scripts/licenses.py target/licenses.txt $notice
mcopy -i "$image@@$((start * 512))" LICENSE ::/system/licenses/gpl-3.0.txt
mcopy -i "$image@@$((start * 512))" target/licenses.txt "$firmware"/LICENCE* ::/system/licenses/
# Nothing of an older kernel is on it that would have to move (crates/files/src/moving.rs).
printf 'state: alone\n' > target/moved.txt
mcopy -i "$image@@$((start * 512))" target/moved.txt ::/system/
mdir -/ -b -i "$image@@$((start * 512))" ::
ls -l "$image"
