# Termkyn: le avisa a la ventana dónde empieza y cómo termina cada comando.
# Se apaga en Ajustes, Comandos.
[ -r ~/.bashrc ] && . ~/.bashrc

if [[ $- == *i* && -z ${__termkyn_listo-} && ${BASH_VERSINFO[0]} -ge 4 ]]; then
    __termkyn_listo=1

    __termkyn_antes() {
        local codigo=$?
        printf '\e]133;D;%s\a\e]7;file://%s%s\a' "$codigo" "$HOSTNAME" "${PWD//%/%25}"
        return $codigo
    }

    # Al final: el aviso puede cambiar cada vez.
    __termkyn_despues() {
        local codigo=$?
        [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A;redraw=last\a\]'$PS1'\[\e]133;B\a\]'
        [[ $PS2 == *'133;P'* ]] || PS2='\[\e]133;P;k=s\a\]'$PS2
        [[ ${PS0-} == *'133;C'* ]] || PS0='\e]133;C\a'${PS0-}
        return $codigo
    }

    if [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == 'declare -a'* ]]; then
        PROMPT_COMMAND=(__termkyn_antes "${PROMPT_COMMAND[@]}" __termkyn_despues)
    elif [[ ${PROMPT_COMMAND-} != *__termkyn_a* ]]; then
        # Si está exportada la heredan otros intérpretes, que no tienen estas funciones: ahí no
        # tiene que hacer nada, ni perder el resultado del último comando.
        __termkyn_a=__termkyn_antes __termkyn_d=__termkyn_despues
        PROMPT_COMMAND='eval "${__termkyn_a-(exit $?)}"'${PROMPT_COMMAND:+$'\n'$PROMPT_COMMAND}$'\n''eval "${__termkyn_d-(exit $?)}"'
    else
        __termkyn_a=__termkyn_antes __termkyn_d=__termkyn_despues
    fi
fi
