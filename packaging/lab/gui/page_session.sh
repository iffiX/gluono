#!/usr/bin/env bash
# The real page in the window program: gluono --dev serve on a scratch root
# with the directory storage lab-nas, and gluono_gui showing its page on the
# virtual display xvfb-run opened. gui_check.sh runs it inside the container
# as the step `page`. It checks that the page draws the storage row, that
# the theme picked on the page comes back from set_theme, and that a change
# of config.json reaches the page as a pushed document. The screenshots go
# to /screenshots when it is mounted.
set -euo pipefail

target="$CARGO_TARGET_DIR/debug"
scratch="$(mktemp -d)"
mkdir -p "$scratch/home" "$scratch/nas" "$scratch/spare"
export GLUONO_DEV_ROOT="$scratch/dev" GLUONO_DEV_SERVICE_PORT=47399 HOME="$scratch/home"
export LANG=zh_CN.UTF-8 LC_ALL=C.UTF-8
unset CARGO_MANIFEST_DIR
cd "$scratch"
config="$GLUONO_DEV_ROOT/config.json"
log="$scratch/serve.log"

openbox >/dev/null 2>&1 &
manager=$!
trap 'kill "$manager" 2>/dev/null || true; pkill -x gluono_gui || true; pkill -x gluono || true' EXIT

# Waits up to 30 s for a command to succeed, polling every 0.25 s.
wait_for() {
    local what="$1"
    shift
    local deadline=$((SECONDS + 30))
    until "$@" >/dev/null 2>&1; do
        if ((SECONDS >= deadline)); then
            echo "page: $what: not after 30 s" >&2
            [[ -f "$log" ]] && tail -20 "$log" >&2
            exit 1
        fi
        sleep 0.25
    done
    echo "page: $what"
}

"$target/gluono" --dev install --yes >/dev/null
"$target/gluono" --dev storage add --yes --kind directory --path "$scratch/nas" --name lab-nas >/dev/null
sed -i 's/"theme": "system"/"theme": "dark"/; s/"language": "system"/"language": "zh-CN"/' "$config"
wait_for "openbox runs" wmctrl -m

"$target/gluono" --dev serve >"$log" 2>&1 &
wait_for "the service answers" curl -fs "http://127.0.0.1:$GLUONO_DEV_SERVICE_PORT/api/version"
"$target/gluono_gui" --dev >"$scratch/gui.log" 2>&1 &
wait_for "the window is shown" xdotool search --onlyvisible --name '^Gluono$'
window="$(xdotool search --onlyvisible --name '^Gluono$' | head -1)"
wait_for "the page asked for the document" grep -q "GET /api/state 200" "$log"

shot="$scratch/shot.png"
# Takes the window into $shot, and into /screenshots/<name> when mounted.
take() {
    import -window "$window" "$shot"
    if [[ -d /screenshots ]]; then
        cp "$shot" "/screenshots/$1"
    fi
}
# Prints the red channel, 0 to 255, of a point of the window.
red_at() {
    import -window "$window" "$shot"
    convert "$shot" -format "%[fx:int(255*p{$1,$2}.r)]" info:
}
# Presses a point of the window's page.
press() {
    xdotool mousemove --window "$window" "$1" "$2" click 1
}
is_dark() { (($(red_at 200 20) < 60)); }
is_light() { (($(red_at 200 20) > 200)); }
# Whether the storage row's dot, at its place on the storages page, is green.
has_storage_row() {
    import -window "$window" "$shot"
    local green
    green="$(convert "$shot" -format "%[fx:int(255*p{36,106}.g)]" info:)"
    ((green > 150))
}

wait_for "the page is dark" is_dark
press 221 736
wait_for "the storages page draws the row of lab-nas" has_storage_row
take window_page_storages.png

press 362 736
sleep 0.5
xdotool mousemove --window "$window" 220 400
for _ in 1 2 3 4 5 6 7 8 9 10; do xdotool click 5; done
sleep 0.5
press 220 551
sleep 0.5
take window_page_theme_picker.png
press 60 666
wait_for "set_theme came back" grep -q "POST /api/actions/set_theme 200" "$log"
wait_for "config.json holds the light theme" grep -q '"theme": "light"' "$config"
wait_for "the page is light" is_light
take window_page_light.png

state_requests="$(grep -c "GET /api/state" "$log")"
"$target/gluono" --dev storage add --yes --kind directory --path "$scratch/spare" --name spare >/dev/null
sed -i 's/"theme": "light"/"theme": "dark"/' "$config"
wait_for "the pushed document turned the page dark" is_dark
press 221 736
sleep 0.5
take window_page_pushed.png
if [[ "$(grep -c "GET /api/state" "$log")" != "$state_requests" ]]; then
    echo "page: the document came from a request, not from the stream" >&2
    exit 1
fi
echo "page: the pushed document arrived with no request of the page"
grep -E "GET /api/events|POST /api/actions" "$log" || true
