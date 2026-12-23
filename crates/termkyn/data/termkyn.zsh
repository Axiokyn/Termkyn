# Termkyn: tells the window where each command starts and how it ends.
# It is turned off in Settings, Commands.
__termkyn_style=${${(%):-%x}:A:h:h}/style

__termkyn_notice() {
    local code=$?
    print -rn -- $'\e]133;D;'$code$'\a\e]7;file://'$HOST${PWD//\%/%25}$'\a'
    __termkyn_prompt $code
    __termkyn_words
    if [[ $PS1 != *'133;A'* ]]; then
        PS1=$'%{\e]133;A\a%}'$PS1$'%{\e]133;B\a%}'
    fi
    [[ $PS2 == *'133;P'* ]] || PS2=$'%{\e]133;P;k=s\a%}'$PS2
    return $code
}

# The prompt chosen in the settings. It is read every time, so a change shows in what is already open.
# It starts no program, and what comes from folders and git goes in psvar: zsh shows it as it is,
# it never runs it.
__termkyn_prompt() {
    emulate -L zsh
    local line='' d r='' x p i n t last='' all='' color=32 mark='❯'
    local on fg bg text
    local -a c
    [[ -r $__termkyn_style ]] && IFS= read -r line < $__termkyn_style
    c=("${(@ps:\x1f:)line}")
    if [[ $#c -ne 32 || $c[1] != 1 || $#mark -ne 1 ]]; then
        # Their own, the one from before.
        [[ $PS1 == *'%31v'* ]] && PS1=${__termkyn_own-'%m%# '}
        return
    fi
    [[ $PS1 == *'%31v'* ]] || typeset -g __termkyn_own=$PS1

    # The folder: the last three, and ~ for the home one.
    d=$PWD
    if [[ -n $HOME && $HOME != / ]]; then
        if [[ $d == $HOME ]]; then
            d='~'
        elif [[ $d == $HOME/* ]]; then
            d="~${d#$HOME}"
        fi
    fi
    x=${d%/*/*/*}
    [[ -n $x && $x != '~' && $x != $d ]] && d="…/${d#$x/}"
    d=${d//[[:cntrl:]]/}
    (( $#d > 40 )) && d="…${d[-39,-1]}"
    psvar[31]=$d

    # The branch, read from git's file (also in the folders of `git worktree`).
    if [[ $c[20] == 1 ]]; then
        p=$PWD
        while :; do
            if [[ -f $p/.git/HEAD && -r $p/.git/HEAD ]]; then
                r=$p/.git/HEAD
                break
            elif [[ -f $p/.git && -r $p/.git ]]; then
                x=''
                IFS= read -r x < $p/.git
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
            IFS= read -r x < $r
            case $x in
                'ref: '*) r=${${x#ref: }#refs/heads/} ;;
                *) r=${x[1,7]} ;;
            esac
            r=${r//[[:cntrl:]]/}
            (( $#r > 40 )) && r="${r[1,39]}…"
        fi
    fi
    psvar[32]=$r

    # The Python environment.
    x=${CONDA_DEFAULT_ENV-}
    [[ $x == base ]] && x=''
    [[ -n ${VIRTUAL_ENV-} ]] && x=${VIRTUAL_ENV##*/}
    x=${x//[[:cntrl:]]/}
    psvar[33]=${x[1,40]}

    local a=$'%{\e[0;' z='m%}'
    [[ $1 == 0 ]] || color=31
    t="${a}1;$color$z$c[8]"
    [[ $c[9] == 1 ]] && all="$t "
    [[ -n $c[6] ]] && all+="${a}90$z$c[6]"
    for i in 0 1 2 3 4; do
        n=$((12 + i * 4))
        on=$c[n] fg=$c[n+1] bg=$c[n+2] text=''
        case $i in
            0)
                # The administrator always shows, and in red.
                (( EUID == 0 )) && on=1 fg=31 bg=41
                text='%n@%m'
                # Without a name of its own (an address, for example) the user is enough.
                x=${HOST%%.*}
                [[ $x == localhost || $x != *[^0-9]* ]] && text='%n'
                ;;
            1) text='%31v' ;;
            2) [[ -n $psvar[32] ]] && text='%32v' ;;
            3) [[ -n $psvar[33] ]] && text='%33v' ;;
            4) text='%T' ;;
        esac
        [[ $on == 1 && -n $text ]] || continue
        text="$c[n+3] $text"
        case $c[2] in
            joined)
                if [[ -n $last ]]; then
                    all+="$a$last;$bg$z$c[4]"
                elif [[ -n $c[3] ]]; then
                    all+="$a$fg$z$c[3]"
                fi
                all+="$a$fg;7$z $text "
                ;;
            apart) all+="${last:+ }$a$fg$z$c[3]$a$fg;7$z$text$a$fg$z$c[5]" ;;
            *) all+="${last:+  }${a}1;$fg$z$text" ;;
        esac
        last=$fg
    done
    [[ $c[2] == joined && -n $last ]] && all+="$a$last$z$c[5]"
    if [[ $c[10] == 1 ]]; then
        all+=$'%{\e[0m%}\n'"${a}90$z$c[7]"
    else
        all+=' '
    fi
    [[ $c[9] == 1 ]] || all+="$t "
    all+=$'%{\e[0m%}'
    # The blank line stays outside the command mark.
    x=''
    [[ $c[11] == 1 ]] && x=$'\n'
    PS1="$x"$'%{\e]133;A\a%}'"$all"$'%{\e]133;B\a%}'
}

# What can be run besides the programs, to color what is typed: once, and again when it changes.
__termkyn_words() {
    local notes=
    [[ -o interactivecomments ]] || notes='#off'
    emulate -L zsh
    zmodload zsh/parameter 2>/dev/null || return
    local had="$#aliases:$#functions:$notes:$PATH"
    [[ $had == ${__termkyn_had-} ]] && return
    typeset -g __termkyn_had=$had
    local -a all
    all=(${(k)aliases} ${${(k)functions}:#_*} ${(k)builtins} $reswords $notes)
    local names="${(j: :)all}" dirs=$PATH
    print -rn -- $'\e]133;W;n='${names//[[:cntrl:];]/}';p='${dirs//[[:cntrl:];]/}$'\a'
}

__termkyn_run() {
    local cmd=${1//\%/%25}
    cmd=${cmd//$'\n'/%0A}
    cmd=${cmd//;/%3B}
    print -rn -- $'\e]133;C;cmdline_url='${cmd//[[:cntrl:]]/}$'\a'
}

# On the first prompt, once the user's own configuration has been read.
__termkyn_start() {
    local code=$?
    precmd_functions=(${precmd_functions:#__termkyn_start} __termkyn_notice)
    preexec_functions=(${preexec_functions:#__termkyn_run} __termkyn_run)
    unfunction __termkyn_start
    (exit $code)
    __termkyn_notice
}

typeset -ga precmd_functions preexec_functions
precmd_functions+=(__termkyn_start)
