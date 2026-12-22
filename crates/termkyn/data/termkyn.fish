# Termkyn: tells the window where each command starts and how it ends.
# It is turned off in Settings, Commands.
if set -q TERMKYN_DATA
    set -g __termkyn_style $TERMKYN_DATA/../style
    set -l rest (string split : -- $XDG_DATA_DIRS | string match -v -- $TERMKYN_DATA)
    if test (count $rest) -gt 0
        set -gx XDG_DATA_DIRS (string join : -- $rest)
    else
        set -e XDG_DATA_DIRS
    end
    set -e TERMKYN_DATA
end

if status is-interactive; and not functions -q __termkyn_folder
    # The prompt chosen in the settings. It is read every time, so a change shows in what is already open.
    # On the first prompt, once the user's own configuration has been read.
    function __termkyn_choose --on-event fish_prompt
        set -l line
        test -r "$__termkyn_style"; and read -l -d '' line <$__termkyn_style
        set -l c (string split \x1f -- (string trim -r -c \n -- "$line"))
        if test (count $c) -eq 32; and test "$c[1]" = 1
            set -g __termkyn_parts $c
            if not set -q __termkyn_ours
                functions -q __termkyn_own; and functions -e __termkyn_own
                functions -q fish_prompt; and functions -c fish_prompt __termkyn_own
                function fish_prompt
                    __termkyn_prompt $status
                end
                set -g __termkyn_ours 1
            end
        else if set -q __termkyn_ours
            # Their own, the one from before.
            set -e __termkyn_ours
            functions -e fish_prompt
            functions -q __termkyn_own; and functions -c __termkyn_own fish_prompt
        end
    end

    function __termkyn_paint
        printf '\e[0;%sm%s' $argv[1] "$argv[2]"
    end

    # What comes from folders and git is written as it is, without its control characters.
    function __termkyn_prompt
        set -l code $argv[1]
        set -l c $__termkyn_parts

        # The folder: the last three, and ~ for the home one.
        set -l d (string replace -r '^'(string escape --style=regex -- $HOME)'(?=/|$)' '~' -- "$PWD" | string join ' ')
        set d (string replace -r '^(?:~|)/?.+?/([^/]+/[^/]+/[^/]+)$' '…/$1' -- $d)
        set d (string replace -ra '[[:cntrl:]]' '' -- $d)
        test (string length -- $d) -gt 40; and set d …(string sub -s -39 -- $d)

        # The branch, read from git's file (also in the folders of `git worktree`).
        set -l r
        if test "$c[20]" = 1
            set -l p "$PWD"
            set -l x
            while true
                if test -f "$p/.git/HEAD" -a -r "$p/.git/HEAD"
                    set r "$p/.git/HEAD"
                    break
                else if test -f "$p/.git" -a -r "$p/.git"
                    read -l -n 4096 y <"$p/.git"
                    set x (string replace -r '^gitdir: ' '' -- "$y")
                    string match -q '/*' -- "$x"; or set x "$p/$x"
                    test -f "$x/HEAD" -a -r "$x/HEAD"; and set r "$x/HEAD"
                    break
                end
                test -n "$p"; or break
                set p (string replace -r '/[^/]*$' '' -- "$p")
            end
            if test -n "$r"
                read -l -n 300 y <"$r"
                if string match -q 'ref: *' -- "$y"
                    set r (string replace -r '^ref: (?:refs/heads/)?' '' -- "$y")
                else
                    set r (string sub -l 7 -- "$y")
                end
                set r (string replace -ra '[[:cntrl:]]' '' -- "$r")
                test (string length -- "$r") -gt 40; and set r (string sub -l 39 -- "$r")…
            end
        end

        # The Python environment, which no longer needs to add itself.
        set -l e
        set -q CONDA_DEFAULT_ENV; and test "$CONDA_DEFAULT_ENV" != base; and set e $CONDA_DEFAULT_ENV
        test -n "$VIRTUAL_ENV"; and set e (string replace -r '.*/' '' -- $VIRTUAL_ENV)
        set e (string sub -l 40 -- (string replace -ra '[[:cntrl:]]' '' -- "$e"))

        # Without a name of its own (an address, for example) the user is enough.
        set -l who $USER
        set -l host (string split -f 1 . -- "$hostname")
        test "$host" != localhost; and string match -qr '[^0-9]' -- "$host"; and set who "$USER@$host"
        set -l clock
        test "$c[28]" = 1; and set clock (date +%H:%M)

        set -l color 32
        test $code -eq 0; or set color 31
        test "$c[11]" = 1; and echo
        printf '\e]133;A\a'
        test "$c[9]" = 1; and __termkyn_paint "1;$color" "$c[8] "
        test -n "$c[6]"; and __termkyn_paint 90 $c[6]
        set -l last
        set -l texts "$who" "$d" "$r" "$e" "$clock"
        for i in 1 2 3 4 5
            set -l n (math 8 + $i x 4)
            set -l on $c[$n]
            set -l fg $c[(math $n + 1)]
            set -l bg $c[(math $n + 2)]
            # The administrator always shows, and in red.
            if test $i -eq 1; and fish_is_root_user
                set on 1
                set fg 31
                set bg 41
            end
            test "$on" = 1 -a -n "$texts[$i]"; or continue
            set -l text $c[(math $n + 3)]" $texts[$i]"
            switch $c[2]
                case joined
                    if test -n "$last"
                        __termkyn_paint "$last;$bg" $c[4]
                    else if test -n "$c[3]"
                        __termkyn_paint $fg $c[3]
                    end
                    __termkyn_paint "$fg;7" " $text "
                case apart
                    test -n "$last"; and printf ' '
                    __termkyn_paint $fg $c[3]
                    __termkyn_paint "$fg;7" $text
                    __termkyn_paint $fg $c[5]
                case '*'
                    test -n "$last"; and printf '  '
                    __termkyn_paint "1;$fg" $text
            end
            set last $fg
        end
        test "$c[2]" = joined -a -n "$last"; and __termkyn_paint $last $c[5]
        if test "$c[10]" = 1
            printf '\e[0m\n'
            __termkyn_paint 90 $c[7]
        else
            printf ' '
        end
        test "$c[9]" = 1; or __termkyn_paint "1;$color" "$c[8] "
        printf '\e[0m\e]133;B\a'
    end

    function __termkyn_folder --on-variable PWD
        printf '\e]7;file://%s%s\a' $hostname (string replace -a % %25 -- $PWD)
    end
    __termkyn_folder

    # From version 4 on, fish already tells the rest by itself.
    if test (string split . -- $version)[1] -lt 4
        function __termkyn_notice --on-event fish_prompt
            printf '\e]133;A\a'
        end
        function __termkyn_run --on-event fish_preexec
            printf '\e]133;C;cmdline_url=%s\a' (string escape --style=url -- "$argv[1]")
        end
        function __termkyn_finish --on-event fish_postexec
            printf '\e]133;D;%s\a' $status
        end
    end
end
