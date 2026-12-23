# Termkyn: tells the window where each command starts and how it ends.
# It is turned off in Settings, Commands.
[ -r ~/.bashrc ] && . ~/.bashrc

if [[ $- == *i* && -z ${__termkyn_ready-} && ${BASH_VERSINFO[0]} -ge 4 ]]; then
    __termkyn_ready=1

    __termkyn_before() {
        local code=$?
        printf '\e]133;D;%s\a\e]7;file://%s%s\a' "$code" "$HOSTNAME" "${PWD//%/%25}"
        return $code
    }

    __termkyn_style=${BASH_SOURCE[0]%/*}/style

    # The prompt chosen in the settings. It is read every time, so a change shows in what is already open.
    # It starts no program, and what comes from folders and git goes in variables: the shell shows
    # them as they are, it never runs them.
    __termkyn_prompt() {
        local IFS=$'\x1f' c d r x p i n t a z color=32 last='' all='' mark='❯'
        c=()
        [[ -r $__termkyn_style ]] && read -r -a c < "$__termkyn_style"
        if [[ ${#c[@]} -ne 32 || ${c[0]} != 1 || ${#mark} -ne 1 ]] || ! shopt -q promptvars; then
            # Their own, the one from before.
            [[ $PS1 == *'$__termkyn_place'* ]] && PS1=${__termkyn_own-'\$ '}
            return
        fi
        [[ $PS1 == *'$__termkyn_place'* ]] || __termkyn_own=$PS1
        IFS=' '

        # The folder: the last three, and ~ for the home one.
        d=$PWD
        if [[ -n ${HOME-} && $HOME != / ]]; then
            case $d in "$HOME") d='~' ;; "$HOME"/*) d="~${d#"$HOME"}" ;; esac
        fi
        x=${d%/*/*/*}
        [[ -n $x && $x != '~' && $x != "$d" ]] && d="…/${d#"$x"/}"
        d=${d//[[:cntrl:]]/}
        (( ${#d} > 40 )) && d="…${d: -39}"
        __termkyn_place=$d

        # The branch, read from git's file (also in the folders of `git worktree`).
        r=''
        if [[ ${c[19]} == 1 ]]; then
            p=$PWD
            while :; do
                if [[ -f $p/.git/HEAD && -r $p/.git/HEAD ]]; then
                    r=$p/.git/HEAD
                    break
                elif [[ -f $p/.git && -r $p/.git ]]; then
                    x=''
                    IFS= read -r -n 4096 x < "$p/.git"
                    x=${x#gitdir: }
                    [[ $x == /* ]] || x=$p/$x
                    [[ -f $x/HEAD && -r $x/HEAD ]] && r=$x/HEAD
                    break
                fi
                [[ -n $p ]] || break
                p=${p%/*}
            done
            if [[ -n $r ]]; then
                x=''
                IFS= read -r -n 300 x < "$r"
                case $x in 'ref: '*) r=${x#ref: } r=${r#refs/heads/} ;; *) r=${x:0:7} ;; esac
                r=${r//[[:cntrl:]]/}
                (( ${#r} > 40 )) && r="${r:0:39}…"
            fi
        fi
        __termkyn_branch=$r

        # The Python environment.
        x=${CONDA_DEFAULT_ENV-}
        [[ $x == base ]] && x=''
        [[ -n ${VIRTUAL_ENV-} ]] && x=${VIRTUAL_ENV##*/}
        x=${x//[[:cntrl:]]/}
        __termkyn_env=${x:0:40}

        a='\[\e[0;' z='m\]'
        [[ $1 == 0 ]] || color=31
        t="${a}1;$color$z${c[7]}"
        [[ ${c[8]} == 1 ]] && all="$t "
        [[ -n ${c[5]} ]] && all+="${a}90$z${c[5]}"
        for i in 0 1 2 3 4; do
            n=$((11 + i * 4))
            local on=${c[n]} fg=${c[n + 1]} bg=${c[n + 2]} text=''
            case $i in
                0)
                    # The administrator always shows, and in red.
                    (( EUID == 0 )) && on=1 fg=31 bg=41
                    text='\u@\h'
                    # Without a name of its own (an address, for example) the user is enough.
                    case ${HOSTNAME%%.*} in localhost | '') text='\u' ;; *[!0-9]*) ;; *) text='\u' ;; esac
                    ;;
                1) text='$__termkyn_place' ;;
                2) [[ -n $__termkyn_branch ]] && text='$__termkyn_branch' ;;
                3) [[ -n $__termkyn_env ]] && text='$__termkyn_env' ;;
                4) text='\A' ;;
            esac
            [[ $on == 1 && -n $text ]] || continue
            text="${c[n + 3]} $text"
            case ${c[1]} in
                joined)
                    if [[ -n $last ]]; then
                        all+="$a$last;$bg$z${c[3]}"
                    elif [[ -n ${c[2]} ]]; then
                        all+="$a$fg$z${c[2]}"
                    fi
                    all+="$a$fg;7$z $text "
                    ;;
                apart)
                    all+="${last:+ }$a$fg$z${c[2]}$a$fg;7$z$text$a$fg$z${c[4]}"
                    ;;
                *) all+="${last:+  }${a}1;$fg$z$text" ;;
            esac
            last=$fg
        done
        [[ ${c[1]} == joined && -n $last ]] && all+="$a$last$z${c[4]}"
        if [[ ${c[9]} == 1 ]]; then
            all+='\[\e[0m\]\n'"${a}90$z${c[6]}"
        else
            all+=' '
        fi
        [[ ${c[8]} == 1 ]] || all+="$t "
        all+='\[\e[0m\]'
        # The blank line stays outside the command mark.
        x=''
        [[ ${c[10]} == 1 ]] && x='\n'
        PS1="$x"'\[\e]133;A;redraw=last\a\]'"$all"'\[\e]133;B\a\]'
    }

    # What can be run besides the programs, to color what is typed: once, and again when it changes.
    __termkyn_words() {
        [[ ${__termkyn_had-} == "${#BASH_ALIASES[@]}:$PATH" ]] && return
        __termkyn_had="${#BASH_ALIASES[@]}:$PATH"
        local all
        all=$(compgen -abk; compgen -A function -X '_*') 2>/dev/null
        all=${all//$'\n'/ }
        printf '\e]133;W;n=%s;p=%s\a' "${all//[[:cntrl:];]/}" "${PATH//[[:cntrl:];]/}"
    }

    # Last: the prompt may change every time.
    __termkyn_after() {
        local code=$?
        __termkyn_prompt $code
        __termkyn_words
        [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A;redraw=last\a\]'$PS1'\[\e]133;B\a\]'
        [[ $PS2 == *'133;P'* ]] || PS2='\[\e]133;P;k=s\a\]'$PS2
        [[ ${PS0-} == *'133;C'* ]] || PS0='\e]133;C\a'${PS0-}
        return $code
    }

    if [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == 'declare -a'* ]]; then
        PROMPT_COMMAND=(__termkyn_before "${PROMPT_COMMAND[@]}" __termkyn_after)
    elif [[ ${PROMPT_COMMAND-} != *__termkyn_a* ]]; then
        # When exported, other shells inherit it without having these functions: there it must do
        # nothing, and not lose the result of the last command.
        __termkyn_a=__termkyn_before __termkyn_d=__termkyn_after
        PROMPT_COMMAND='eval "${__termkyn_a-(exit $?)}"'${PROMPT_COMMAND:+$'\n'$PROMPT_COMMAND}$'\n''eval "${__termkyn_d-(exit $?)}"'
    else
        __termkyn_a=__termkyn_before __termkyn_d=__termkyn_after
    fi
fi
