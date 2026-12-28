#!/bin/sh
# Installs own-your-code: downloads the program for this computer, checks it and opens its menu.
#
#   curl -fsSL https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.sh | sh
#
# Words after "sh -s --" go to the program instead of the menu:
#
#   curl -fsSL https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.sh | sh -s -- install --yes
#
# It writes only to ~/.own-your-code and to a temporary folder. To download from somewhere else,
# set OWN_YOUR_CODE_DOWNLOAD to an address (http://, https://, file://) or to a folder.

set -eu

repository=https://github.com/JakubRzadzki/own-your-code
base=${OWN_YOUR_CODE_DOWNLOAD:-$repository/releases/latest/download}

fail() {
    printf '%s\n' "$@" >&2
    exit 1
}

has() {
    command -v "$1" >/dev/null 2>&1
}

# Which of the released programs runs on this computer.
find_target() {
    system=$(uname -s)
    machine=$(uname -m)
    # On an Apple chip a shell can itself run in the Intel emulation, and then it says x86_64.
    if [ "$system" = Darwin ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
        machine=arm64
    fi

    case "$system $machine" in
        "Linux x86_64" | "Linux amd64") target=x86_64-unknown-linux-musl ;;
        "Linux aarch64" | "Linux arm64") target=aarch64-unknown-linux-musl ;;
        "Darwin x86_64") target=x86_64-apple-darwin ;;
        "Darwin arm64") target=aarch64-apple-darwin ;;
        MINGW* | MSYS* | CYGWIN* | Windows*)
            fail "On Windows, run this line in PowerShell instead:" "" \
                "  irm https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.ps1 | iex"
            ;;
        *)
            fail "There is no program for $system $machine, only for Linux and macOS (x86_64 and arm64) and Windows." \
                "The skills work without it, only the commit reminder does not:" "" \
                "  npx skills add JakubRzadzki/own-your-code"
            ;;
    esac
}

download() {
    case "$base" in
        http://* | https://*)
            if has curl; then
                curl -fsSL --retry 2 -o "$temp/$1" "$base/$1"
            elif has wget; then
                wget -q -O "$temp/$1" "$base/$1"
            else
                fail "This needs curl or wget to download the program, and neither is installed."
            fi
            ;;
        *) cp "${base#file://}/$1" "$temp/$1" ;;
    esac || fail "Cannot download $base/$1" \
        "Is this computer online, and is there space on its disk? Error 404 means that there is no release" \
        "for it yet. See $repository/releases"
}

check_sum() {
    expected=
    while read -r sum file; do
        if [ "$file" = "$1" ]; then
            expected=$sum
            break
        fi
    done <"$temp/SHA256SUMS"
    if has sha256sum; then
        actual=$(sha256sum <"$temp/$1")
    elif has shasum; then
        actual=$(shasum -a 256 <"$temp/$1")
    else
        fail "This needs sha256sum or shasum to check the download, and neither is installed." \
            "Nothing was installed."
    fi
    # The tools print more than the sum. An empty sum must never count as equal.
    if [ -z "$expected" ] || [ "${actual%% *}" != "$expected" ]; then
        fail "The checksum of $1 is wrong, so nothing was installed. Try again in a few minutes."
    fi
}

# One line to copy, for the shell of this user. We do not touch their settings.
print_path_line() {
    case ":$PATH:" in
        *":$bin:"*) return ;;
    esac

    # shellcheck disable=SC2016 # Their shell has to expand $HOME and $PATH, not this one.
    line='export PATH="$HOME/.own-your-code/bin:$PATH"'
    case "${SHELL:-}" in
        */zsh) line="printf '\\n%s\\n' '$line' >> ~/.zshrc" ;;
        # -U makes fish remember it. Without that, some systems forget it with the terminal.
        */fish) line="fish_add_path -U ~/.own-your-code/bin" ;;
        */bash)
            settings=.bashrc
            if [ "$system" = Darwin ]; then
                # Terminals on macOS start login shells. Those read the first of these files only,
                # so a new .bash_profile would switch off an existing .profile.
                settings=.profile
                if [ -f "$HOME/.bash_profile" ]; then settings=.bash_profile; fi
            fi
            line="printf '\\n%s\\n' '$line' >> ~/$settings"
            ;;
        *)
            echo
            echo "To start it as own-your-code, put this line into the settings of your shell:"
            printf '\n  %s\n' "$line"
            return
            ;;
    esac
    echo
    echo "To start it as own-your-code, run this line once and open a new terminal:"
    printf '\n  %s\n' "$line"
}

main() {
    if [ -z "${HOME:-}" ]; then
        fail "HOME is not set, so there is no home folder to install into."
    fi
    find_target
    archive=own-your-code-$target.tar.gz
    bin=$HOME/.own-your-code/bin
    program=$bin/own-your-code

    temp=$(mktemp -d "${TMPDIR:-/tmp}/own-your-code.XXXXXX")
    trap 'rm -rf "$temp" "$program.new"' EXIT
    # Some shells skip the line above when they are interrupted, unless they are told to exit.
    trap 'exit 1' HUP INT TERM

    echo "Downloading $archive"
    download "$archive"
    download SHA256SUMS
    check_sum "$archive"
    tar -xzf "$temp/$archive" -C "$temp" || fail "Cannot unpack $archive. Are tar and gzip installed?"

    mkdir -p "$bin"
    cp "$temp/own-your-code" "$program.new"
    chmod 755 "$program.new"
    version=$("$program.new" --version) ||
        fail "The downloaded program does not start on this computer, so nothing was installed."
    # Renaming is one step: a reminder that starts right now gets the old or the new program,
    # never half of one.
    mv -f "$program.new" "$program"
    echo "Installed $version in ~/.own-your-code/bin"

    # With "curl | sh" the standard input is this script, so the menu needs the terminal itself.
    # /dev/tty exists even where there is no terminal. Only opening it tells.
    status=0
    if (: </dev/tty) 2>/dev/null; then
        "$program" "$@" </dev/tty || status=$?
    elif [ $# -gt 0 ]; then
        "$program" "$@" || status=$?
    else
        echo
        echo "There is no terminal for the menu here. To install without questions, run:"
        echo
        echo "  ~/.own-your-code/bin/own-your-code install --yes"
    fi

    # After "uninstall" there is nothing left to start.
    if [ -x "$program" ]; then
        print_path_line
    fi
    exit "$status"
}

# Nothing above runs by itself, and without the last bracket this line does not either.
# So half a download does nothing.
{ main "$@"; }
