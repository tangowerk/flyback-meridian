#!/bin/sh
# Says where the secret key for updates is: scripts/update-key.sh
# FLYBACK_UPDATE_KEY names it, else it is ~/.config/flyback/update.key. Until 1.0 the old places count, too, after the new ones: LUNEO_BEAM_UPDATE_KEY and
# ~/.config/luneo-beam/update.key.
set -eu
key=${FLYBACK_UPDATE_KEY:-${LUNEO_BEAM_UPDATE_KEY:-}}
for file in "$HOME/.config/flyback/update.key" "$HOME/.config/luneo-beam/update.key"; do
    [ -n "$key" ] || [ ! -e "$file" ] || key=$file
done
# One that is named and isn't there: never another one instead.
[ -n "$key" ] && [ -r "$key" ] || { echo "no key for updates${key:+: $key}. FLYBACK_UPDATE_KEY names one, flyback update keygen makes one (docs/updates.md)" >&2; exit 1; }
echo "$key"
