#!/bin/sh
# RMA: add this Linux computer or Mac to your Cloud as a machine.
#
#   curl -fsSL https://rma.sh/install.sh | sh -s -- <code>
#
# The code comes from RMA > Machines > Add a machine. It works once, for an
# hour. This installs RMA for your user, joins it to your Cloud and keeps it
# running. Nothing runs as root, and RMA only connects out: it never listens on
# the network.
#
#   sh install.sh <code>               install and join
#   sh install.sh                      update RMA on a machine that has joined
#   sh install.sh --uninstall          stop and remove (keeps chats)
#   sh install.sh --uninstall --purge  also delete its chats and keys
#
# Run as root on a Linux server, it installs for the user you came from with
# sudo, or for a user of its own called rma.
#
# Environment:
#   RMA_CODE              the code, in place of the argument
#   OPENREMOTE_VERSION    a release tag (default: the latest)
#   OPENREMOTE_BINARY     install this program instead of downloading one
#   OPENREMOTE_INSTANCE   a name, for a second install beside the first
#   OPENREMOTE_RELEASES   where releases are (default: GitHub)
#   OPENREMOTE_INSTALLERS where this script is (default: https://rma.sh)
#   OPENREMOTE_CLOUD_API, OPENREMOTE_AUTH_ISSUER
#                         another backend (RMA puts these in the command when
#                         you use one)
#
# How it ends: 0 done, 10 RMA does not run on this system, 11 an administrator
# is needed once, 12 installed but not running, 13 could not join, 1 anything
# else. The app reads these when it installs over SSH.
#
# Everything is in functions and the last line calls main, so nothing runs
# before the script has arrived whole.

set -eu

UNSUPPORTED=10
NEEDS_ADMINISTRATOR=11
NOT_RUNNING=12
NOT_JOINED=13

say() { printf '%s\n' "$*"; }
end() {
    ends_with="$1"
    shift
    printf 'rma: %s\n' "$*" >&2
    exit "$ends_with"
}
fail() { end 1 "$@"; }
has() { command -v "$1" >/dev/null 2>&1; }

usage() {
    say "usage: sh install.sh [<code>] | sh install.sh --uninstall [--purge]"
}

# A person at a terminal can answer a question; the app over SSH cannot.
asks() { [ "${RMA_SETUP:-}" != "ssh" ] && (: </dev/tty) 2>/dev/null; }

preflight() {
    system="$(uname -s)"
    arch="$(uname -m)"
    case "$system" in
        Linux)
            case "$arch" in
                x86_64 | amd64) asset="openremote-daemon-linux-x86_64" ;;
                aarch64 | arm64) asset="openremote-daemon-linux-aarch64" ;;
                *) end "$UNSUPPORTED" "RMA runs on x86_64 and ARM64 Linux, and this is $arch" ;;
            esac
            sums="SHA256SUMS"
            ;;
        Darwin)
            asset="openremote-daemon-macos-universal"
            sums="SHA256SUMS-cli-macos-universal"
            ;;
        *) end "$UNSUPPORTED" "RMA runs on Linux, macOS and Windows, and this is $system" ;;
    esac
    has curl || fail "curl is needed. Install it, then run this again"
}

# Absolute paths only, and nothing that would break a line of a service file.
check_path() {
    case "$1" in
        /?*) ;;
        *) fail "$2 must be an absolute path: $1" ;;
    esac
    case "$1" in
        *'%'* | *'"'* | *'\'* | *'&'* | *'<'* | *'>'*) fail "$2 can't contain % \" \\ & < or >: $1" ;;
    esac
}

paths() {
    instance="${OPENREMOTE_INSTANCE:-}"
    case "$instance" in
        "") suffix="" ;;
        *[!a-z0-9-]*) fail "OPENREMOTE_INSTANCE may only use a-z, 0-9 and -" ;;
        *) suffix="-$instance" ;;
    esac
    data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
    check_path "$HOME" "HOME"
    check_path "$data_home" "XDG_DATA_HOME"
    check_path "$config_home" "XDG_CONFIG_HOME"
    root="$data_home/openremote$suffix"
    bin="$root/bin/openremote-daemon"
    data="${OPENREMOTE_DATA_DIR:-$root/data}"
    check_path "$data" "OPENREMOTE_DATA_DIR"
    unit_name="openremote$suffix.service"
    unit_dir="$config_home/systemd/user"
    unit="$unit_dir/$unit_name"
    label="sh.rma.machine$suffix"
    agent="$HOME/Library/LaunchAgents/$label.plist"
    user="$(id -un)"
    uid="$(id -u)"
    changed=0
}

# ---- run as root ----

# Chats run what agents write, so never as root. The user this was started from
# with sudo gets the machine, or on a server that only has root, one called rma.
as_a_user() {
    [ "$system" = "Linux" ] || fail "run this as your own user, without sudo"
    has runuser || fail "run this as the user that chats should run as, not root"
    who="${SUDO_USER:-}"
    if [ -z "$who" ] || [ "$who" = "root" ]; then
        who="rma"
        if ! id "$who" >/dev/null 2>&1; then
            [ "$mode" = "install" ] || fail "RMA is not installed here"
            has useradd || fail "run this as the user that chats should run as, not root"
            shell="/bin/sh"
            [ ! -x /bin/bash ] || shell="/bin/bash"
            useradd --create-home --shell "$shell" "$who" || fail "could not create the user $who"
            say "Created the user rma. Chats run as it, so they cannot read projects in /root."
        fi
    fi
    if [ "$mode" = "install" ] && has loginctl; then
        loginctl enable-linger "$who" >/dev/null 2>&1 || true
    fi
    from="${OPENREMOTE_INSTALLERS:-https://rma.sh}"
    script="$(curl -fsSL "$from/install.sh")" || fail "could not download $from/install.sh"
    home="$(getent passwd "$who" | cut -d: -f6)"
    set -- "PATH=/usr/local/bin:/usr/bin:/bin" "HOME=$home" "USER=$who" "LOGNAME=$who" "RMA_CODE=$code"
    for name in RMA_SETUP OPENREMOTE_VERSION OPENREMOTE_BINARY OPENREMOTE_INSTANCE OPENREMOTE_RELEASES \
        OPENREMOTE_INSTALLERS OPENREMOTE_CLOUD_API OPENREMOTE_AUTH_ISSUER; do
        eval "value=\${$name:-}"
        [ -z "$value" ] || set -- "$@" "$name=$value"
    done
    options=""
    [ "$mode" = "install" ] || options="--uninstall"
    [ "$purge" = "0" ] || options="$options --purge"
    cd /
    # The code goes with the script, not on a command line others can read.
    # shellcheck disable=SC2086
    {
        for pair in "$@"; do
            printf "%s='%s'; export %s\n" "${pair%%=*}" \
                "$(printf '%s' "${pair#*=}" | sed "s/'/'\\\\''/g")" "${pair%%=*}"
        done
        printf '%s\n' "$script"
    } | runuser -u "$who" -- env -i /bin/sh -s -- $options
}

# ---- the program ----

sha256() {
    if has sha256sum; then
        sha256sum "$1" | cut -d' ' -f1
    elif has shasum; then
        shasum -a 256 "$1" | cut -d' ' -f1
    else
        fail "sha256sum (or shasum) is needed to check the download"
    fi
}

# The release in use: the one an update left, or the installed program's.
release_here() {
    [ -x "$bin" ] || return 0
    kept=""
    [ ! -f "$root/keep.json" ] ||
        kept="$(sed -n 's/^ *"current": *"\([0-9.]*\)".*/\1/p' "$root/keep.json" | head -n 1)"
    if [ -n "$kept" ]; then
        say "$kept"
    else
        "$bin" --version </dev/null 2>/dev/null | sed -n 's/^openremote-daemon //p'
    fi
}

fetch() {
    mkdir -p "$root/bin"
    # Beside the install, so that the final move is atomic and a /tmp that
    # nothing may run from does not matter.
    tmp="$(mktemp -d "$root/.install.XXXXXX")"
    trap 'rm -rf "${tmp:?}"' EXIT
    if [ -n "${OPENREMOTE_BINARY:-}" ]; then
        [ -f "$OPENREMOTE_BINARY" ] || fail "OPENREMOTE_BINARY is not a file: $OPENREMOTE_BINARY"
        cp "$OPENREMOTE_BINARY" "$tmp/$asset"
    else
        releases="${OPENREMOTE_RELEASES:-https://github.com/morewebs/RMA/releases}"
        case "$releases" in
            https://*) proto="=https" ;;
            *) proto="=http,https" ;;
        esac
        tag="${OPENREMOTE_VERSION:-}"
        if [ -z "$tag" ]; then
            # Resolved once, so that the program and its checksum come from
            # the same release.
            latest="$(curl --proto "$proto" -fsSLI -o /dev/null -w '%{url_effective}' "$releases/latest")" ||
                fail "could not reach $releases"
            tag="${latest##*/}"
        fi
        if [ "$(release_here)" = "${tag#v}" ]; then
            say "RMA ${tag#v} is already here."
            return
        fi
        say "Downloading RMA ${tag#v}"
        base="$releases/download/$tag"
        curl --proto "$proto" -fsSL -o "$tmp/$asset" "$base/$asset" || fail "could not download $base/$asset"
        curl --proto "$proto" -fsSL -o "$tmp/sums" "$base/$sums" || fail "that release has no $sums"
        want="$(awk -v f="$asset" '$2 == f || $2 == "*"f { print $1 }' "$tmp/sums")"
        [ -n "$want" ] || fail "$sums does not list $asset"
        [ "$(sha256 "$tmp/$asset")" = "$want" ] || fail "the download does not match its checksum, so it was not installed"
    fi
    chmod 0755 "$tmp/$asset"
    "$tmp/$asset" --version </dev/null >/dev/null 2>&1 ||
        end "$UNSUPPORTED" "RMA does not run on this system. On Linux it needs glibc 2.28 or newer"
    if [ -f "$bin" ] && [ ! -f "$root/keep.json" ] && cmp -s "$tmp/$asset" "$bin"; then
        return
    fi
    changed=1
}

# The installed program wins over what updates left: that is what running this
# again is for. Nothing may run from there while it changes.
place() {
    [ "$changed" = "1" ] || return 0
    [ ! -f "$bin" ] || stop_service
    mv -f "$tmp/$asset" "$bin"
    rm -rf "${root:?}/versions"
    rm -f "${root:?}/keep.json" "${root:?}/next.json"
}

daemon() { OPENREMOTE_DATA_DIR="$data" "$bin" "$@" </dev/null; }
device_in() { OPENREMOTE_DATA_DIR="$1" "$bin" status </dev/null 2>/dev/null | sed -n 's/^Device: //p'; }

# A computer whose RMA app is signed in is a machine already. Joining it a
# second time would show it twice.
the_app_is_here() {
    [ -z "$suffix" ] && [ ! -d "$data" ] && [ -d "$HOME/.openremote" ] || return 1
    device="$(device_in "$HOME/.openremote")"
    [ -n "$device" ]
}

join() {
    mkdir -p "$data"
    chmod 0700 "$data"
    joined="now"
    if daemon status >/dev/null 2>&1; then
        joined="before"
        [ -z "$code" ] || say "This computer has joined before, so the code was not used."
    else
        [ -n "$code" ] ||
            end "$NOT_JOINED" "this computer is not in your Cloud yet. Get a command from RMA > Machines > Add a machine"
        daemon enroll "$code" >/dev/null || end "$NOT_JOINED" "could not join. A code works once, for an hour"
    fi
    device="$(device_in "$data")"
}

# ---- Linux: a systemd user service ----

unit_text() {
    say "[Unit]"
    say "Description=RMA machine"
    say "StartLimitIntervalSec=0"
    say ""
    say "[Service]"
    say "ExecStart=\"$bin\" keep"
    say "Environment=\"OPENREMOTE_DATA_DIR=$data\""
    # Apps are found on PATH: include the usual folders of a user.
    say "Environment=\"PATH=$HOME/.local/bin:$HOME/.npm-global/bin:$HOME/.bun/bin:/usr/local/bin:/usr/bin:/bin\""
    for name in OPENREMOTE_CLOUD_API OPENREMOTE_AUTH_ISSUER OPENREMOTE_RELEASES; do
        eval "value=\${$name:-}"
        [ -z "$value" ] || say "Environment=\"$name=$value\""
    done
    say "Restart=always"
    say "RestartSec=5"
    # 78: not in a Cloud, or removed from it. Starting again would not help.
    say "RestartPreventExitStatus=78"
    say "KillMode=mixed"
    say "TimeoutStopSec=30"
    say ""
    say "[Install]"
    say "WantedBy=default.target"
}

user_systemd() {
    has systemctl || return 1
    XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$uid}"
    export XDG_RUNTIME_DIR
    systemctl --user show-environment >/dev/null 2>&1
}

# A user's services stop when they sign out, unless the user lingers. That also
# starts the user's systemd where nobody has signed in.
linger() {
    has loginctl || return 0
    [ ! -f "/var/lib/systemd/linger/$user" ] || return 0
    loginctl --no-ask-password enable-linger "$user" >/dev/null 2>&1 && return
    if has sudo; then
        sudo -n loginctl enable-linger "$user" >/dev/null 2>&1 && return
        if asks; then
            say "RMA keeps running after you sign out. Allowing that takes your password once."
            sudo loginctl enable-linger "$user" </dev/tty && return
        fi
    fi
    end "$NEEDS_ADMINISTRATOR" "run this on it once, then try again: sudo loginctl enable-linger $user"
}

wait_for_systemd() {
    tries=0
    until user_systemd; do
        tries=$((tries + 1))
        [ "$tries" -lt 10 ] || return 1
        sleep 1
    done
}

# ---- Mac: a launch agent ----

plist_text() {
    say '<?xml version="1.0" encoding="UTF-8"?>'
    say '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">'
    say '<plist version="1.0"><dict>'
    say "<key>Label</key><string>$label</string>"
    say "<key>ProgramArguments</key><array><string>$bin</string><string>keep</string></array>"
    say '<key>RunAtLoad</key><true/>'
    say '<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>'
    say '<key>ProcessType</key><string>Interactive</string>'
    say '<key>ExitTimeOut</key><integer>30</integer>'
    say '<key>EnvironmentVariables</key><dict>'
    say "<key>OPENREMOTE_DATA_DIR</key><string>$data</string>"
    say "<key>PATH</key><string>$HOME/.local/bin:$HOME/.npm-global/bin:$HOME/.bun/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>"
    for name in OPENREMOTE_CLOUD_API OPENREMOTE_AUTH_ISSUER OPENREMOTE_RELEASES; do
        eval "value=\${$name:-}"
        [ -z "$value" ] || say "<key>$name</key><string>$value</string>"
    done
    say '</dict></dict></plist>'
}

# The addresses this machine was installed with. A later run that does not name
# them must not take it to another Cloud, or tell another one that it left.
known_addresses() {
    for name in OPENREMOTE_CLOUD_API OPENREMOTE_AUTH_ISSUER OPENREMOTE_RELEASES; do
        eval "value=\${$name:-}"
        [ -z "$value" ] || continue
        if [ "$system" = "Darwin" ]; then
            [ -f "$agent" ] || continue
            value="$(sed -n "s|^<key>$name</key><string>\(.*\)</string>\$|\1|p" "$agent")"
        else
            [ -f "$unit" ] || continue
            value="$(sed -n "s|^Environment=\"$name=\(.*\)\"\$|\1|p" "$unit")"
        fi
        [ -n "$value" ] || continue
        eval "$name=\$value"
        export "${name?}"
    done
}

# What goes into a service file as it is.
check_environment() {
    for name in OPENREMOTE_CLOUD_API OPENREMOTE_AUTH_ISSUER OPENREMOTE_RELEASES; do
        eval "value=\${$name:-}"
        case "$value" in
            *'"'* | *'&'* | *'<'* | *'>'* | *'%'* | *'\'*) fail "$name can't contain % \" \\ & < or >" ;;
        esac
    done
}

# ---- the service, on either ----

stop_service() {
    if [ "$system" = "Darwin" ]; then
        launchctl bootout "gui/$uid/$label" >/dev/null 2>&1 || true
    elif user_systemd; then
        systemctl --user stop "$unit_name" >/dev/null 2>&1 || true
    fi
}

service_runs() {
    if [ "$system" = "Darwin" ]; then
        launchctl print "gui/$uid/$label" 2>/dev/null | grep -q 'state = running'
    else
        systemctl --user is-active --quiet "$unit_name"
    fi
}

service() {
    if [ "$system" = "Darwin" ]; then
        launchctl print "gui/$uid" >/dev/null 2>&1 ||
            end "$NOT_RUNNING" "RMA is installed, and starts when $user signs in on this Mac's own screen. Nobody is signed in there now, so sign in and run this again"
        mkdir -p "$HOME/Library/LaunchAgents"
        plist_text >"$tmp/service"
        file="$agent"
    else
        wait_for_systemd ||
            end "$NOT_RUNNING" "RMA is installed, but this Linux runs no systemd to keep it running. Under WSL, turn systemd on in /etc/wsl.conf"
        mkdir -p "$unit_dir"
        unit_text >"$tmp/service"
        file="$unit"
    fi
    if [ "$changed" = "0" ] && cmp -s "$tmp/service" "$file" && service_runs; then
        return
    fi
    stop_service
    mv -f "$tmp/service" "$file"
    rm -f "${data:?}/mcp-port"
    if [ "$system" = "Darwin" ]; then
        # The one before may take a moment to be gone.
        tries=0
        until launchctl bootstrap "gui/$uid" "$agent" >/dev/null 2>&1; do
            tries=$((tries + 1))
            [ "$tries" -lt 30 ] || end "$NOT_RUNNING" "macOS did not start RMA. Its log is in $root/log"
            sleep 1
        done
    else
        systemctl --user daemon-reload
        systemctl --user enable "$unit_name" >/dev/null 2>&1 || true
        systemctl --user restart "$unit_name" || true
    fi
}

# Done is only said once RMA itself answers.
answers() {
    tries=0
    while [ "$tries" -lt 30 ]; do
        port="$(cat "$data/mcp-port" 2>/dev/null || true)"
        case "$port" in
            "" | *[!0-9]*) ;;
            *) curl -fsS --noproxy '*' --max-time 2 -o /dev/null "http://127.0.0.1:$port/healthz" 2>/dev/null && return ;;
        esac
        tries=$((tries + 1))
        sleep 1
    done
    end "$NOT_RUNNING" "RMA is installed, but it did not start. Its log is in $root/log"
}

summary() {
    if [ "${RMA_SETUP:-}" = "ssh" ]; then
        say "RMA_JOINED=$joined"
        say "RMA_DEVICE=$device"
        return
    fi
    say ""
    say "RMA $(release_here) is running. This computer is a machine in your Cloud."
    say "  log:       $root/log"
    say "  uninstall: curl -fsSL https://rma.sh/install.sh | sh -s -- --uninstall"
}

# ---- removing it ----

uninstall() {
    [ -d "$root" ] || fail "RMA is not installed here"
    if [ "$system" = "Darwin" ]; then
        stop_service
        rm -f "$agent"
    elif user_systemd; then
        systemctl --user disable --now "$unit_name" >/dev/null 2>&1 || true
        ! service_runs || fail "RMA could not be stopped, so nothing was removed"
        rm -f "$unit"
        systemctl --user daemon-reload >/dev/null 2>&1 || true
    elif [ -f "$unit" ]; then
        fail "RMA could not be stopped from here, so nothing was removed. Run this signed in as $user"
    fi
    left=1
    if [ -x "$bin" ]; then
        daemon unenroll >/dev/null 2>&1 || left=0
    fi
    rm -rf "${root:?}/bin" "${root:?}/versions" "${root:?}/log"
    rm -f "${root:?}/keep.json" "${root:?}/next.json" "${root:?}/keep.lock" "${root:?}/online" "${root:?}/state-before.json"
    if [ "$purge" = "1" ]; then
        rm -rf "${data:?}"
        rmdir "$root" 2>/dev/null || true
        say "RMA is removed, with its chats and keys."
    else
        say "RMA is removed. Its chats are kept in $data. Add --purge to delete them."
    fi
    if [ "$left" = "0" ]; then
        say "It could not be taken off your account from here. Remove it in RMA > Machines."
    fi
}

main() {
    code="${RMA_CODE:-}"
    mode="install"
    purge="0"
    for arg in "$@"; do
        case "$arg" in
            --uninstall) mode="uninstall" ;;
            --purge) purge="1" ;;
            -h | --help)
                usage
                exit 0
                ;;
            -*) fail "unknown option: $arg" ;;
            *) code="$arg" ;;
        esac
    done
    case "$code" in
        *[!A-Za-z0-9_-]*) end "$NOT_JOINED" "that does not look like a code from RMA" ;;
    esac
    unset RMA_CODE
    preflight
    if [ "$(id -u)" = "0" ]; then
        as_a_user
        return
    fi
    paths
    known_addresses
    if [ "$mode" = "uninstall" ]; then
        uninstall
        return
    fi
    check_environment
    [ "$system" != "Linux" ] || linger
    fetch
    place
    if the_app_is_here; then
        # Nothing of this install is needed then, and it made only this folder.
        rm -f "$bin"
        rmdir "$root/bin" 2>/dev/null || true
        joined="before"
        if [ "${RMA_SETUP:-}" = "ssh" ]; then
            summary
        else
            say "This computer is a machine already, through its RMA app."
            say "To keep it available with the app closed, open Machines there and press Keep it available."
        fi
        return
    fi
    join
    service
    answers
    summary
}

main "$@"
