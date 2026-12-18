# Termkyn: le avisa a la ventana dónde empieza y cómo termina cada comando.
# Se apaga en Ajustes, Comandos.
__termkyn_aviso() {
    local codigo=$?
    print -rn -- $'\e]133;D;'$codigo$'\a\e]7;file://'$HOST${PWD//\%/%25}$'\a'
    if [[ $PS1 != *'133;A'* ]]; then
        PS1=$'%{\e]133;A\a%}'$PS1$'%{\e]133;B\a%}'
    fi
    [[ $PS2 == *'133;P'* ]] || PS2=$'%{\e]133;P;k=s\a%}'$PS2
    return $codigo
}

__termkyn_corre() {
    local orden=${1//\%/%25}
    orden=${orden//$'\n'/%0A}
    orden=${orden//;/%3B}
    print -rn -- $'\e]133;C;cmdline_url='${orden//[[:cntrl:]]/}$'\a'
}

# Con el primer aviso, cuando ya se leyó la configuración de cada uno.
__termkyn_inicio() {
    local codigo=$?
    precmd_functions=(${precmd_functions:#__termkyn_inicio} __termkyn_aviso)
    preexec_functions=(${preexec_functions:#__termkyn_corre} __termkyn_corre)
    unfunction __termkyn_inicio
    (exit $codigo)
    __termkyn_aviso
}

typeset -ga precmd_functions preexec_functions
precmd_functions+=(__termkyn_inicio)
