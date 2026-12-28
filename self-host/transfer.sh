#!/bin/sh
# Files go in a private folder beside this script. Pairing and backup-sync
# use the running server. A full backup needs both services stopped.
set -eu
umask 077
# Docker would read the commands typed or pasted after this one.
exec < /dev/null
usage() {
    cat >&2 <<'HELP'
sh transfer.sh browser-key      Copy the key that unlocks the web diary
sh transfer.sh pair NAME        Create a private device file
sh transfer.sh backup [DATE]    Save Sync, the web diary and keys. Stop both first
sh transfer.sh restore FOLDER   Bring that backup back into a new Compose project
sh transfer.sh backup-sync      Save only the records that reached Sync
sh transfer.sh upgrade          Back up, then move to the version in this folder

With a DATE, the web diary comes from its automatic backup of that day.
HELP
    exit 2
}
die() { printf '%s\n' "$*" >&2; exit 1; }

# Find containers and volumes by Compose's own labels, so a forgotten
# COMPOSE_FILE cannot quietly leave the web diary out of a backup.
find_project() {
    project=$(docker compose config | sed -n 's/^name: *//p' | tr -d "\"'")
    [ -n "$project" ] || die "Run this from the self-host folder with Docker Compose available."
}
service() {
    docker ps -aq --filter "label=com.docker.compose.project=$project" \
        --filter "label=com.docker.compose.service=$1" --filter "label=com.docker.compose.oneoff=False"
}
volume() {
    docker volume ls -q --filter "label=com.docker.compose.project=$project" \
        --filter "label=com.docker.compose.volume=$1"
}
holds() {
    contents=$(tar -tf "$folder/$1")
    printf '%s\n' "$contents" | grep -qxF "$2" ||
        die "There is no $3 to back up yet. Start Nutriterm once first."
}
in_web() {
    tool=$1
    shift
    # Once an upgrade has built the new image, only that one may be left.
    image=$(docker inspect --format '{{.Image}}' "$web")
    docker image inspect "$image" > /dev/null 2>&1 ||
        image=$(docker inspect --format '{{.Config.Image}}' "$web")
    docker run --rm --pull never --network none --volumes-from "$web:ro" --entrypoint "$tool" "$image" "$@"
}
# The automatic backups stay where they are. One can stand in for the diary.
save_web() {
    set -- --exclude=./diary/automatic-backups .
    [ -z "$day" ] || set -- --exclude='./diary/diary.sqlite3*' \
        --transform='s|^diary[.]sqlite3$|./diary/diary.sqlite3|' "$@" -C "$copies/$day" diary.sqlite3
    in_web tar -cf - -C /data "$@" > "$folder/web.tar"
}

# What a new terminal needs to manage this project.
settings() {
    printf 'COMPOSE_PROJECT_NAME=%s COMPOSE_FILE=%s NUTRITERM_PORT=%s NUTRITERM_WEB_PORT=%s' \
        "$project" "$COMPOSE_FILE" "${NUTRITERM_PORT:-8174}" "${NUTRITERM_WEB_PORT:-8175}"
    [ "${NUTRITERM_LISTEN:-127.0.0.1}" = 127.0.0.1 ] || printf ' NUTRITERM_LISTEN=%s' "$NUTRITERM_LISTEN"
    [ -z "${NUTRITERM_WEB_ORIGIN:-}" ] ||
        printf " NUTRITERM_WEB_ORIGIN='%s' NUTRITERM_SOURCE_URL='%s'" "$NUTRITERM_WEB_ORIGIN" "$1"
    [ "${NUTRITERM_WEB_BARCODE_DOWNLOADS:-0}" != 1 ] || printf ' NUTRITERM_WEB_BARCODE_DOWNLOADS=1'
    [ "${NUTRITERM_SYNC_BACKUPS:-1}" != 0 ] || printf ' NUTRITERM_SYNC_BACKUPS=0'
}

# The source folder builds its images. The Docker kit has no source and
# downloads the exact images its Compose files name.
get_images() {
    if [ -e Dockerfile ]; then docker compose build; else docker compose pull; fi
}

# A failed run leaves its folder named unfinished, never a finished name.
full_backup() {
    find_project
    [ -z "$(docker ps -q --filter "label=com.docker.compose.project=$project")" ] ||
        die "Nutriterm is running. For Web and Sync, first select both files in this terminal:
  export COMPOSE_FILE=compose.yaml:compose.web.yaml
For Sync alone, use export COMPOSE_FILE=compose.yaml instead.
Run docker compose stop, back up, then run docker compose start."
    sync=$(service sync)
    web=$(service web)
    [ -n "$sync" ] ||
        die "The Compose project \"$project\" has no stopped Nutriterm server. Check COMPOSE_PROJECT_NAME."
    [ -n "$web" ] || [ -z "$(volume webdiary)" ] ||
        die "This project also has a web diary. Include it, then try again.
  export COMPOSE_FILE=compose.yaml:compose.web.yaml && docker compose create"
    copies=/data/diary/automatic-backups
    if [ -n "$day" ]; then
        [ -n "$web" ] || die "This project has no web diary."
        days=$(in_web ls "$copies" 2>/dev/null) || days=
        printf '%s\n' "$days" | grep -qxF "$day" ||
            die "There is no automatic backup from $day. The web diary has:
${days:-none yet}"
    fi
    mkdir -p private
    folder=$(mktemp -d "$PWD/private/unfinished.XXXXXXXX")
    docker cp "$sync:/data/." - > "$folder/sync.tar"
    holds sync.tar ./diary.json "Sync store"
    if [ -n "$web" ]; then
        save_web
        holds web.tar ./diary/diary.sqlite3 "web diary"
    fi
    saved="$PWD/private/backup-$(date +%Y-%m-%d-%H%M%S)"
    [ ! -e "$saved" ] || die "$saved already exists. Try again in a moment."
    mv "$folder" "$saved"
    printf 'Saved a full backup in %s\n' "$saved"
    [ -z "$day" ] || echo "The web diary in it is from $day."
    echo "It holds your diary and keys. Keep it private, with a copy on another disk."
}

# Sync starts as a new server. A device that synced after this backup must
# review a fresh merge, not mistake older records for new changes.
full_restore() {
    [ -s "$1/sync.tar" ] || die "Choose the folder printed by sh transfer.sh backup."
    COMPOSE_FILE=compose.yaml
    [ ! -e "$1/web.tar" ] || COMPOSE_FILE=compose.yaml:compose.web.yaml
    export COMPOSE_FILE
    find_project
    [ -z "$(service sync)$(service web)$(volume diary)$(volume webdiary)" ] ||
        die "The Compose project \"$project\" already has a diary, and restoring never replaces it.
Use another project and ports in this terminal, then try again.
  export COMPOSE_PROJECT_NAME=nutritermrecovered NUTRITERM_PORT=8374 NUTRITERM_WEB_PORT=8375"
    trap 'echo "The restore did not finish. Your backup is unchanged. Choose a new COMPOSE_PROJECT_NAME to try again." >&2' EXIT
    get_images
    tar -xOf "$1/sync.tar" ./diary.json | docker compose run --rm --no-deps -T sync restore -
    docker compose up -d sync
    [ ! -e "$1/web.tar" ] ||
        docker compose run --rm --no-deps -T --entrypoint tar web \
            -xpf - -C /data --exclude=./diary/sync.json \
            --exclude=./diary/web-updates.json --exclude=./diary/desktop-updates.json \
            --exclude=./diary/web-barcodes.json --exclude=./diary/desktop-barcodes.json \
            --exclude=./diary/web-assistants.json < "$1/web.tar"
    docker compose up -d
    trap - EXIT
    printf 'Restored to the Compose project "%s". Use these settings in each new terminal.\n' "$project"
    printf '  export %s\n' "$(settings "${NUTRITERM_SOURCE_URL:-}")"
    echo "Pair the web diary and each device again. Their old device files no longer work."
}

running_value() {
    docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$1" | sed -n "s/^$2=//p"
}
# Run from the new release's folder. The new images come first, so the
# running version stays up if that fails. Ports and settings carry over.
upgrade() {
    find_project
    sync=$(service sync)
    web=$(service web)
    [ -n "$sync" ] ||
        die "The Compose project \"$project\" has no Nutriterm server. Find its name with docker compose ls -a, then run
  export COMPOSE_PROJECT_NAME=that-name"
    [ -n "$web" ] || [ -z "$(volume webdiary)" ] ||
        die "This project also has a web diary. Start it from the old folder with both Compose files, then try again."
    if [ -z "${COMPOSE_FILE:-}" ]; then
        COMPOSE_FILE=compose.yaml
        [ -z "$web" ] || COMPOSE_FILE=compose.yaml:compose.web.yaml
        export COMPOSE_FILE
    fi
    [ -z "$web" ] || docker compose config --services | grep -qxF web ||
        die "Include the web diary, then try again.
  export COMPOSE_FILE=compose.yaml:compose.web.yaml"
    published=$(docker inspect --format \
        '{{range $port, $to := .HostConfig.PortBindings}}{{range $to}}{{$port}} {{.HostPort}}{{println}}{{end}}{{end}}' "$sync")
    : "${NUTRITERM_PORT:=$(printf '%s\n' "$published" | sed -n 's|^8174/tcp ||p' | head -n 1)}"
    : "${NUTRITERM_WEB_PORT:=$(printf '%s\n' "$published" | grep -v '^8174/tcp ' | sed -n 's|^[0-9]*/tcp ||p' | head -n 1)}"
    [ -n "$NUTRITERM_PORT" ] || die "Set NUTRITERM_PORT to the port you use for Sync, then try again."
    [ -n "$NUTRITERM_WEB_PORT" ] || NUTRITERM_WEB_PORT=8175
    : "${NUTRITERM_LISTEN:=$(docker inspect --format \
        '{{with index .HostConfig.PortBindings "8174/tcp"}}{{(index . 0).HostIp}}{{end}}' "$sync")}"
    : "${NUTRITERM_SYNC_BACKUPS=$(running_value "$sync" NUTRITERM_SYNC_BACKUPS)}"
    export NUTRITERM_PORT NUTRITERM_WEB_PORT NUTRITERM_LISTEN NUTRITERM_SYNC_BACKUPS
    if [ -n "$web" ]; then
        : "${NUTRITERM_WEB_ORIGIN=$(running_value "$web" NUTRITERM_WEB_ORIGIN)}"
        : "${NUTRITERM_WEB_BARCODE_DOWNLOADS=$(running_value "$web" NUTRITERM_WEB_BARCODE_DOWNLOADS)}"
        source=$(running_value "$web" NUTRITERM_SOURCE_URL)
        # A fixed link still points at the old version's source.
        case "$source" in
            '' | *'{version}'*) : "${NUTRITERM_SOURCE_URL=$source}" ;;
            *) [ -n "${NUTRITERM_SOURCE_URL:-}" ] ||
                die "Set NUTRITERM_SOURCE_URL to the source for this version, then try again. It was
  $source" ;;
        esac
        export NUTRITERM_WEB_ORIGIN NUTRITERM_WEB_BARCODE_DOWNLOADS NUTRITERM_SOURCE_URL
    fi
    get_images
    docker compose stop
    # Any failure before the swap brings the old version back.
    trap 'echo "Nothing was upgraded. Starting the version you had." >&2; docker compose start' EXIT
    full_backup
    trap 'echo "The new version did not start. Your backup is unchanged. To go back, run this in the old folder.
  $(settings "${source:-}") docker compose up -d --build" >&2' EXIT
    docker compose up -d --no-build --wait --wait-timeout 90
    sleep 3
    for id in $(service sync) $(service web); do
        [ "$(docker inspect --format '{{.State.Running}} {{.RestartCount}}' "$id")" = "true 0" ] || {
            docker compose logs --tail 20 >&2
            exit 1
        }
    done
    trap - EXIT
    echo "Upgraded. Check your diary, then update your other devices. Keep the old folder until you have."
    printf 'Use these settings in each new terminal.\n  export %s\n' "$(settings "${NUTRITERM_SOURCE_URL:-}")"
}

day=
case "$#:${1:-}" in
    2:backup)
        case "$2" in
            [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]) day=$2; full_backup; exit ;;
            *) usage ;;
        esac ;;
    2:pair) name="$2.token" ;;
    1:backup-sync) name="diary.backup.json" ;;
    1:browser-key) name="browser.key" ;;
    1:backup) full_backup; exit ;;
    1:upgrade) upgrade; exit ;;
    2:restore) full_restore "$2"; exit ;;
    *) usage ;;
esac
case "$name" in *[!a-zA-Z0-9_.-]*) echo "Invalid file name" >&2; exit 2;; esac
mkdir -p private
folder=$(mktemp -d "$PWD/private/transfer.XXXXXXXX")
if [ "$1" = browser-key ]; then
    docker compose cp web:/data/browser.key "$folder/$name"
    chmod 600 "$folder/$name"
    printf 'Private file saved in %s\n' "$folder"
    exit
fi
container="nutriterm-${folder##*.}"
if [ "$1" = pair ]; then
    docker compose exec -T sync /nutriterm-sync prepare "${container}-$name"
elif ! docker compose exec -T sync /nutriterm-sync backup "/data/${container}-$name"; then
    rmdir "$folder"
    exit 1
fi
trap 'docker compose exec -T sync /nutriterm-sync collected "${container}-$name"' EXIT
docker compose cp "sync:/data/${container}-$name" "$folder/$name"
chmod 600 "$folder/$name"
if [ "$1" = pair ]; then
    docker compose exec -T sync /nutriterm-sync register "$2" "${container}-$name"
fi
printf 'Private file saved in %s\n' "$folder"
