#!/bin/sh
# Stands in for ssh in the tests of machine_setup. The host's name says how it
# behaves; nothing connects anywhere.
key='AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl'
check='' known=''
while [ $# -gt 0 ]; do
    case "$1" in
        -T) shift ;;
        -p) shift 2 ;;
        -o)
            case "$2" in
                StrictHostKeyChecking=*) check="${2#*=}" ;;
                UserKnownHostsFile=*) known="${2#*=\"}" known="${known%%\"*}" ;;
            esac
            shift 2
            ;;
        --) shift; break ;;
        *) echo "unexpected argument: $1" >&2; exit 2 ;;
    esac
done
host="$1" command="$2"

if [ "$check" = accept-new ]; then
    [ "$host" = new.example ] && echo "$host ssh-ed25519 $key" >"$known"
    echo "$host: Permission denied (publickey)." >&2
    exit 255
fi
case "$host" in
    new.example)
        if [ -z "$known" ] || ! grep -q "$key" "$known"; then
            echo 'Host key verification failed.' >&2
            exit 255
        fi
        ;;
    password.example) echo 'me@h: Permission denied (publickey,password).' >&2; exit 255 ;;
    refused.example) echo 'me@h: Permission denied (publickey).' >&2; exit 255 ;;
    away.example) echo 'ssh: connect to host h port 22: Connection timed out' >&2; exit 255 ;;
    slow.example) exec sleep 60 ;;
    moved.example)
        echo '@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @' >&2
        echo 'Host key verification failed.' >&2
        exit 255
        ;;
esac
case "$command" in
    uname*)
        echo 'Welcome!'
        [ "$host" = old.example ] && echo 'Linux armv7l' || echo 'Linux x86_64'
        ;;
    'sh -s')
        script="$(cat)"
        case "$script" in *"RMA_CODE='mwe_code'"*) ;; *) exit 3 ;; esac
        if [ "$host" = sudo.example ]; then
            echo 'rma: run this once: sudo loginctl enable-linger me' >&2
            exit 11
        fi
        echo 'RMA_DEVICE=0197f3a0-0000-7000-8000-000000000001'
        ;;
esac
