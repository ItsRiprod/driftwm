step() { printf '\n==> %s\n' "$*"; }
note() { printf '    %s\n' "$*"; }
fail() {
    printf '%s: %s\n' "${0##*/}" "$*" >&2
    exit 1
}
starts() { "$1/driftwm" --version >/dev/null 2>&1; }
previous_build() {
    _previous=
    for _dir in "$1"/*/; do
        _dir=${_dir%/}
        [ -L "$_dir" ] && continue
        expr "x${_dir##*/}" \< "x$2" >/dev/null || continue
        starts "$_dir" && _previous=$_dir
    done
    [ -n "$_previous" ] && printf '%s\n' "$_previous"
}
