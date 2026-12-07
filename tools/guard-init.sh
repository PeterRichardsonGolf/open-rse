#!/bin/sh
# Creates or extends the private denylist that tools/check_public.sh reads, from this machine:
# the user name, the host name, git's global name and email, the ssh config's Host and HostName
# values, the names in /etc/hosts and the local IPv4 addresses. Run it again after anything
# changes; it only adds what is missing and never removes a line (the manual section is yours:
# add your real name, other names and aliases, accounts, project names, addresses there).
#
# The file lives outside the repository, mode 600, and must never be committed or quoted:
#   ${RR_GUARD_DENYLIST:-~/.config/rogue-reborn/guard-denylist.txt}
# Format: one entry a line, `#` comments; matched case-insensitively as a whole word or phrase
# (IP addresses exactly). A line `meta-ok:ENTRY` is allowed in a commit's author and committer
# name and email only, and blocked everywhere else.
set -eu

list=${RR_GUARD_DENYLIST:-$HOME/.config/rogue-reborn/guard-denylist.txt}
umask 077
mkdir -p "$(dirname "$list")"
# What it harvests from this machine must never land in a repository
if git -C "$(dirname "$list")" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "guard-init: $list is inside a git work tree; choose a path outside any repository" >&2
    exit 1
fi
if [ ! -e "$list" ]; then
    cat > "$list" <<'EOF'
# Private denylist for tools/check_public.sh. Never commit or quote this file.
# One entry a line; `meta-ok:ENTRY` is allowed in commit author/committer fields only.
# --- manual section: add your real name, aliases, accounts, project names, addresses ---

# --- added by tools/guard-init.sh (it only appends below; edit freely) ---
EOF
fi
chmod 600 "$list"

# add TEXT: append it unless it is there already (as an entry or a meta-ok entry), too short, or common
add() {
    text=$1
    [ -n "$text" ] || return 0
    [ "${#text}" -ge 3 ] || return 0
    case $(printf '%s' "$text" | tr 'A-Z' 'a-z') in
        root|localhost|user|users|git|admin|home|local|localdomain|ip6-localhost|ip6-loopback|ip6-allnodes|ip6-allrouters|ip6-localnet|ip6-mcastprefix) return 0 ;;
    esac
    if grep -qixF -- "$text" "$list" || grep -qixF -- "meta-ok:$text" "$list"; then
        return 0
    fi
    printf '%s\n' "$text" >> "$list"
}

add "$(id -un 2>/dev/null || true)"
add "${USER:-}"
add "$(hostname 2>/dev/null || true)"
add "$(hostname -s 2>/dev/null || true)"
add "$(git config --global user.name 2>/dev/null || true)"
email=$(git config --global user.email 2>/dev/null || true)
add "$email"

if [ -r "$HOME/.ssh/config" ]; then
    # Host and HostName values; patterns with wildcards or negations are skipped
    sed -n 's/^[[:space:]]*[Hh][Oo][Ss][Tt][[:space:]]\{1,\}//p; s/^[[:space:]]*[Hh][Oo][Ss][Tt][Nn][Aa][Mm][Ee][[:space:]]\{1,\}//p' "$HOME/.ssh/config" |
        tr ' \t' '\n\n' | grep -v '[*?!]' | while read -r h; do add "$h"; done
fi

if [ -r /etc/hosts ]; then
    sed 's/#.*//' /etc/hosts | awk 'NF > 1 { for (i = 2; i <= NF; i++) print $i }' | while read -r h; do add "$h"; done
fi

if command -v ip >/dev/null 2>&1; then
    ip -4 -o addr show 2>/dev/null | awk '{ split($4, a, "/"); print a[1] }'
elif command -v hostname >/dev/null 2>&1; then
    hostname -I 2>/dev/null | tr ' ' '\n'
fi | while read -r ip; do
    case $ip in
        ''|127.*|172.17.*|172.18.*) ;;
        *) add "$ip" ;;
    esac
done

total=$(grep -vc '^[[:space:]]*\(#\|$\)' "$list" || true)
echo "guard-init: $total entries in $list (mode $(stat -c %a "$list" 2>/dev/null || echo 600))"
echo "Review the manual section: add your real name, aliases and anything else that must not be published."
