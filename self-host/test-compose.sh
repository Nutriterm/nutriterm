#!/usr/bin/env bash
# Isolated real-image exercise on a disposable Linux worker. Never target
# the operator's compose project, credentials or published ports.
set -euo pipefail
umask 077
[[ ${NUTRITERM_COMPOSE_TEST:-} == 1 ]] || { echo "Set NUTRITERM_COMPOSE_TEST=1 on a machine without your own diary." >&2; exit 2; }
cd "$(dirname "$0")"
unset NUTRITERM_WEB_ORIGIN NUTRITERM_SOURCE_URL NUTRITERM_WEB_BARCODE_DOWNLOADS COMPOSE_PROJECT_NAME
# The default name must not depend on the folder. Only read it here.
[[ $(docker compose -f compose.yaml config | head -1) == "name: nutriterm" ]]
export COMPOSE_FILE=compose.yaml:compose.web.yaml
check_barcode_flag() {
    docker compose config --format json | python3 -c '
import json, sys
services = json.load(sys.stdin)["services"]
flag = "NUTRITERM_WEB_BARCODE_DOWNLOADS"
assert services["web"]["environment"][flag] == sys.argv[1]
assert flag not in services["sync"].get("environment", {})
' "$1"
}
check_barcode_flag 0
NUTRITERM_WEB_BARCODE_DOWNLOADS=1 check_barcode_flag 1
echo "Extra barcodes default to off and can be enabled on Web alone"
[[ ${1:-} != --config-only ]] || exit 0
first="nutriterm-test-$(mktemp -d test.XXXXXXXX | tr '[:upper:].' '[:lower:]-')"
second="$first-restored"
export COMPOSE_PROJECT_NAME=$first
ports() {
    read -r NUTRITERM_PORT NUTRITERM_WEB_PORT < <(python3 -c '
import socket
a,b=socket.socket(),socket.socket()
for s in (a,b): s.bind(("127.0.0.1",0))
print(a.getsockname()[1],b.getsockname()[1])')
    export NUTRITERM_PORT NUTRITERM_WEB_PORT
}
ports
docker compose config -q
[[ -z $(docker compose ps -aq) ]]
docker compose --dry-run up -d --build
docker compose build
teardown() {
    export COMPOSE_FILE=compose.yaml:compose.web.yaml
    for COMPOSE_PROJECT_NAME in "$first" "$second" "$first-kit"; do
        export COMPOSE_PROJECT_NAME
        docker compose ps -a
        docker compose logs --tail 6 | grep -E 'Error|failed|permission|denied|ready|invalid|Usage|attach|error' || true
        docker compose --dry-run down && docker compose down
    done
    [[ -z ${registry:-} ]] || docker stop "$registry"
}
trap teardown EXIT
docker compose up -d --no-build
ready() {
    for port in "$NUTRITERM_PORT" "$NUTRITERM_WEB_PORT"; do
        echo "Waiting for port $port"
        curl --fail --silent --show-error --retry 10 --retry-all-errors --retry-delay 2 --max-time 4 \
            "http://127.0.0.1:$port/healthz" -o /dev/null
    done
    echo "Both services responded"
}
# Run a transfer command and print the private folder it names.
transfer() { sh transfer.sh "$@" | sed -n 's/^\(Private file saved\|Saved a full backup\) in //p'; }
refused() {
    local reason=$1 output
    shift
    if output=$("$@" 2>&1); then
        echo "Expected a refusal from $*" >&2
        exit 1
    fi
    grep -q -- "$reason" <<< "$output" || { printf '%s\n' "$output" >&2; exit 1; }
}
# Act as a browser on the published port, using the browser key file.
diary() {
    python3 - "http://127.0.0.1:$NUTRITERM_WEB_PORT" "$@" <<'PY'
import json, sys, urllib.request
origin, key, action, *args = sys.argv[1:]
day = "2031-06-11"

def post(path, body, **headers):
    request = urllib.request.Request(origin + path, body.encode(), {"Origin": origin, **headers})
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.load(response)

session = post("/api/unlock", open(key).read())["session"]

def call(method, *params):
    reply = post("/api/request", json.dumps({"method": method, "args": params}),
                 Authorization="Bearer " + session, **{"Content-Type": "application/json"})
    assert "error" not in reply, reply
    return reply["value"]

if action == "set":
    call("setDailyMealTime", day, *args)
elif action == "opt-in":
    assert call("setUpdateChecks", True)
    assert call("updateStatus")["enabled"]
    assert call("barcodeOnlineAlways", True)
elif action == "check-default":
    assert not call("updateStatus")["enabled"]
    assert not call("barcodeOnlineStatus")["always"]
elif action == "times":
    meals = call("day", day)["tables"]["daily_meals"]
    print(*sorted(f"{m['meal_name']}={m['meal_time']}" for m in meals if m["meal_time"]))
elif action == "pair":
    status = call("syncStatus")
    assert status["server"] is None, "an old pairing survived"
    call("syncConnect", status["allowedServer"], open(args[0]).read())
    plan = call("syncPreview", call("syncStatus")["pairingId"])
    # Both sides have to disagree. An edit that only adds something joins.
    assert plan["conflicts"] == args[1:], plan["conflicts"]
    prefer = {key: "local" for key in plan["conflicts"]} or None
    if prefer:
        call("syncPlan", plan["preview_id"], prefer)
    assert call("syncApply", plan["preview_id"], prefer)["applied"]
PY
}
ready

# Nothing has synced. The Sync-only copy must not look like a diary backup.
refused "full backup" sh transfer.sh backup-sync
# Commands pasted after this one stay for the shell.
[[ $(printf 'next\n' | { sh transfer.sh pair test-device >&2; cat; }) == next ]]
key=$(transfer browser-key)/browser.key
token=$(transfer pair webhost)/webhost.token
test -s private/transfer.*/test-device.token
diary "$key" set Breakfast 07:45
diary "$key" opt-in
diary "$key" pair "$token"
copy=$(transfer backup-sync)/diary.backup.json
grep -q "07:45" "$copy"
docker compose --dry-run restart --no-deps sync
docker compose restart --no-deps sync
ready
cmp "$copy" "$(transfer backup-sync)/diary.backup.json"
echo "Independent sync restart preserved web access and backup contents"

# A full backup holds the unsynced edit, even if COMPOSE_FILE is forgotten.
diary "$key" set Lunch 12:30
refused "is running" sh transfer.sh backup
# A new shell selects only Sync. Following the refusal must stop Web too.
unset COMPOSE_FILE
refused "export COMPOSE_FILE=compose.yaml:compose.web.yaml" sh transfer.sh backup
export COMPOSE_FILE=compose.yaml:compose.web.yaml
docker compose stop
full=$(COMPOSE_FILE=compose.yaml transfer backup)
ls -l "$full"
grep -qxF ./browser.key <<< "$(tar -tf "$full/web.tar")"
[[ $(stat -c %a "$full") == 700 && $(stat -c %a "$full/web.tar") == 600 ]]
refused "already has a diary" sh transfer.sh restore "$full"
docker compose start
ready
[[ $(diary "$key" times) == "Breakfast=07:45 Lunch=12:30" ]]
compgen -G 'private/unfinished.*' && exit 1
echo "Full backup refused a running server and left the original in place"

# The web diary copies itself soon after it starts. Go back to that copy.
for _ in {1..60}; do
    daily=$(docker compose exec -T web ls /data/diary/automatic-backups 2>/dev/null) || daily=
    [[ -z $daily ]] || break
    sleep 1
done
[[ $daily =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]
diary "$key" set Lunch 14:00
# An assistant's key is in the backup but must not work after a restore.
docker compose exec -T web sh -c 'umask 077; echo "{\"utc_offset\":0,\"keys\":[]}" > /data/diary/web-assistants.json'
docker compose stop
refused "$daily" sh transfer.sh backup 2000-01-01
compgen -G 'private/unfinished.*' && exit 1
dated=$(transfer backup "$daily")
listed=$(tar -tf "$dated/web.tar")
[[ $(grep -cxF ./diary/diary.sqlite3 <<< "$listed") == 1 && $listed != *automatic-backups* ]]
grep -qxF ./diary/web-assistants.json <<< "$listed"
docker compose start
ready
[[ $(diary "$key" times) == "Breakfast=07:45 Lunch=14:00" ]]
diary "$key" set Lunch 12:30
echo "A full backup can take the web diary from its automatic copy"

# Upgrade from a second folder in a new shell, with nothing remembered.
next=$(mktemp -d "$PWD/next.XXXXXXXX")
tar -cf - -C .. --exclude='./self-host/next.*' --exclude='./self-host/private' --exclude=target --exclude=node_modules . | tar -xf - -C "$next"
upgrade() { (cd "$next/self-host" && env -u COMPOSE_FILE -u NUTRITERM_PORT -u NUTRITERM_WEB_PORT "$@" sh transfer.sh upgrade); }
refused "has no Nutriterm server" upgrade COMPOSE_PROJECT_NAME="$first-absent"
before=$(docker compose ps -q web)
cp "$next/web/Dockerfile" "$next/kept"
echo "RUN false" >> "$next/web/Dockerfile"
if upgrade; then exit 1; fi
[[ $(docker compose ps -q web) == "$before" ]]
ready
cp "$next/kept" "$next/web/Dockerfile"
cp "$next/self-host/compose.web.yaml" "$next/compose.kept"
sed -i 's|exec /app/nutriterm-web|exec /app/missing|' "$next/self-host/compose.web.yaml"
grep -q "exec /app/missing" "$next/self-host/compose.web.yaml"
if upgrade 2> "$next/failed"; then exit 1; fi
cat "$next/failed" >&2
back=$(sed -n 's/^  \(COMPOSE_PROJECT_NAME=.*--build\)$/\1/p' "$next/failed")
[[ -n $back && $back != *NUTRITERM_WEB_ORIGIN* ]]
env -u COMPOSE_PROJECT_NAME -u COMPOSE_FILE -u NUTRITERM_PORT -u NUTRITERM_WEB_PORT sh -c "$back"
ready
[[ $(diary "$key" times) == "Breakfast=07:45 Lunch=12:30" ]]
echo "The printed command brought back the version and diary from before a failed upgrade"
cp "$next/compose.kept" "$next/self-host/compose.web.yaml"
echo 'LABEL nutriterm.test=next' >> "$next/web/Dockerfile"
upgrade
ready
[[ $(docker inspect --format '{{index .Config.Labels "nutriterm.test"}}' "$(docker compose ps -q web)") == next ]]
[[ $(diary "$key" times) == "Breakfast=07:45 Lunch=12:30" ]]
compgen -G "$next/self-host/private/backup-*/web.tar"
echo "Upgraded from a new folder with the same ports, project and diary"

# Move the same diary to ready-made images, using a kit with no source in it.
# The registry runs here, on this computer only.
images=$(mktemp -d "$PWD/images.XXXXXXXX")
registry=$(docker run -d --rm -p 127.0.0.1::5000 registry:2)
address=$(docker port "$registry" 5000/tcp | head -n 1)
python3 -B package-docker/build.py image "$images"
python3 -B package-docker/build.py kit --registry "$address" "$images"
(cd "$images" && sha256sum -c nutriterm-docker-*.sha256)
tar -xzf "$images"/nutriterm-docker-*.tar.gz -C "$images"
kit=$(find "$images" -mindepth 1 -maxdepth 1 -type d)
in_kit() { (cd "$kit" && env -u COMPOSE_FILE "$@"); }
kit_upgrade() { in_kit env -u NUTRITERM_PORT -u NUTRITERM_WEB_PORT sh transfer.sh upgrade; }
image_of() { docker inspect --format '{{.Config.Image}}' "$(docker compose ps -q "$1")"; }
before=$(docker compose ps -q web)
if kit_upgrade; then exit 1; fi
[[ $(docker compose ps -q web) == "$before" ]]
ready
echo "A kit whose images can't be downloaded left the running version alone"
for name in sync web; do
    file=$(basename "$images/nutriterm-$name"-*.oci.tar)
    version=${file#"nutriterm-$name-"}
    docker run --rm --network host -v "$images:/images:ro" quay.io/skopeo/stable copy --all --preserve-digests \
        --dest-tls-verify=false "oci-archive:/images/$file" "docker://$address/nutriterm-$name:${version%.oci.tar}"
done
kit_upgrade
ready
for name in sync web; do [[ $(image_of "$name") == "$address/nutriterm-$name:"*@sha256:* ]]; done
[[ $(diary "$key" times) == "Breakfast=07:45 Lunch=12:30" ]]
echo "Moved from a source build to ready-made images with the same ports, project and diary"

# Start a new diary from the kit, exactly as its README says.
export COMPOSE_PROJECT_NAME=$first-kit
ports
in_kit docker compose up -d
ready
fresh=$(in_kit sh transfer.sh browser-key | sed -n 's/^Private file saved in //p')/browser.key
paired=$(in_kit sh transfer.sh pair webhost | sed -n 's/^Private file saved in //p')/webhost.token
diary "$fresh" set Dinner 18:15
diary "$fresh" pair "$paired"
in_kit docker compose stop
kept=$(in_kit sh transfer.sh backup | sed -n 's/^Saved a full backup in //p')
grep -qxF ./browser.key <<< "$(tar -tf "$kept/web.tar")"
in_kit docker compose start
ready
[[ $(diary "$fresh" times) == "Dinner=18:15" ]]
echo "The kit started, paired and backed up a new diary"

# Restore beside the original, without choosing the overlay file by hand.
export COMPOSE_PROJECT_NAME=$second
ports
COMPOSE_FILE=compose.yaml sh transfer.sh restore "$dated"
ready
listed=$(docker compose exec -T web ls /data/diary)
[[ $listed == *diary.sqlite3* && $listed != *web-assistants.json* ]]
diary "$key" check-default
[[ $(diary "$key" times) == "Breakfast=07:45 Lunch=12:30" ]]
code=$(curl --silent --output /dev/null --write-out '%{http_code}' \
    --header @<(printf 'Authorization: Bearer %s' "$(tr -d '\n' < "$token")") "http://127.0.0.1:$NUTRITERM_PORT/v1/diary")
[[ $code == 401 ]]
diary "$key" set Breakfast 08:00
diary "$key" pair "$(transfer pair webhost)/webhost.token" layout/2031-06-11
[[ $(diary "$key" times) == "Breakfast=08:00 Lunch=12:30" ]]
restored=$(transfer backup-sync)/diary.backup.json
grep -q "12:30" "$restored"
grep -q "08:00" "$restored"
[[ $(grep -o '"diary_id":"[^"]*"' "$restored") != $(grep -o '"diary_id":"[^"]*"' "$copy") ]]
refused "already has a diary" sh transfer.sh restore "$full"
echo "Restored web and Sync as a new server with both edits and a fresh pairing"

# The browser origin setting reaches the web host with its source link rule.
docker compose stop web
if NUTRITERM_WEB_ORIGIN=https://diary.invalid timeout 60 docker compose run --rm --no-deps -T web > origin.log 2>&1; then
    exit 1
fi
grep -q NUTRITERM_SOURCE_URL origin.log
echo "Compose forwards an HTTPS origin and still requires the source link"

# The owner's own address survives an upgrade, and a new shell that follows
# what the upgrade printed. A plain "up" there would drop it.
export NUTRITERM_WEB_ORIGIN=https://diary.invalid NUTRITERM_SOURCE_URL='https://source.invalid/{version}.tar.gz'
docker compose up -d
unset NUTRITERM_WEB_ORIGIN NUTRITERM_SOURCE_URL
printed=$(sh transfer.sh upgrade | sed -n 's/^  export //p')
env -u COMPOSE_PROJECT_NAME -u COMPOSE_FILE -u NUTRITERM_PORT -u NUTRITERM_WEB_PORT \
    sh -c "export $printed; docker compose up -d"
running=$(docker inspect --format '{{json .Config.Env}}' "$(docker compose ps -q web)")
[[ $running == *'"NUTRITERM_WEB_ORIGIN=https://diary.invalid"'* ]]
[[ $running == *'"NUTRITERM_SOURCE_URL=https://source.invalid/{version}.tar.gz"'* ]]
echo "Your own web address survives an upgrade and a new terminal"

# Other devices at home can connect once the owner asks for it. An upgrade and
# a new terminal keep that.
near=$(python3 -c '
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.connect(("192.0.2.1", 9))
print(s.getsockname()[0])')
answers() { curl --silent --output /dev/null --write-out '%{http_code}' "${@:3}" "http://$near:$1$2" || true; }
[[ $(answers "$NUTRITERM_WEB_PORT" /healthz) == 000 && $(answers "$NUTRITERM_PORT" /healthz) == 000 ]]
NUTRITERM_LISTEN=0.0.0.0 docker compose up -d
at_home() {
    for _ in {1..60}; do
        [[ $(answers "$NUTRITERM_WEB_PORT" /healthz) != 204 ]] || break
        sleep 1
    done
    [[ $(answers "$NUTRITERM_WEB_PORT" /healthz) == 204 && $(answers "$NUTRITERM_PORT" /healthz) == 204 ]]
}
at_home
[[ $(answers "$NUTRITERM_WEB_PORT" / --header "Host: example.org:$NUTRITERM_WEB_PORT") == 403 ]]
printed=$(sh transfer.sh upgrade | sed -n 's/^  export //p')
[[ $printed == *NUTRITERM_LISTEN=0.0.0.0* ]]
at_home
echo "Your home network can connect after you allow it, and an upgrade keeps that"
