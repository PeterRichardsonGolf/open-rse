#!/bin/sh
# Installs the guard's git hooks: pre-commit (staged changes), commit-msg (the message) and
# pre-push (everything a push would send; the reverse-engineering check applies to remotes other
# than the private repository, whose URL contains "rogue-reborn-blackops"). A missing denylist
# makes every hook refuse: create it with tools/guard-init.sh.
#
#   tools/install-hooks.sh
set -eu

dir=$(git rev-parse --git-path hooks)
mkdir -p "$dir"

install_hook() {
    name=$1
    body=$2
    hook="$dir/$name"
    if [ -e "$hook" ] && ! grep -q 'check_public' "$hook"; then
        mv "$hook" "$hook.old"
        echo "kept the existing $name hook as $hook.old"
    fi
    cat > "$hook" <<HOOK
#!/bin/sh
# Installed by tools/install-hooks.sh
top=\$(git rev-parse --show-toplevel)
guard="\$top/tools/check_public.sh"
if [ ! -x "\$guard" ]; then
    echo "$name: \$guard is missing; refusing" >&2
    exit 1
fi
$body
HOOK
    chmod +x "$hook"
    echo "installed $hook"
}

install_hook pre-commit 'exec "$guard" --staged'
install_hook commit-msg 'exec "$guard" --message "$1"'
install_hook pre-push 'exec "$guard" --prepush "${1:-}" "${2:-}"'
