# Termkyn: le avisa a la ventana dónde empieza y cómo termina cada comando.
# Se apaga en Ajustes, Comandos.
if set -q TERMKYN_DATOS
    set -l resto (string split : -- $XDG_DATA_DIRS | string match -v -- $TERMKYN_DATOS)
    if test (count $resto) -gt 0
        set -gx XDG_DATA_DIRS (string join : -- $resto)
    else
        set -e XDG_DATA_DIRS
    end
    set -e TERMKYN_DATOS
end

if status is-interactive; and not functions -q __termkyn_carpeta
    function __termkyn_carpeta --on-variable PWD
        printf '\e]7;file://%s%s\a' $hostname (string replace -a % %25 -- $PWD)
    end
    __termkyn_carpeta

    # Desde la versión 4, fish ya avisa solo lo demás.
    if test (string split . -- $version)[1] -lt 4
        function __termkyn_aviso --on-event fish_prompt
            printf '\e]133;A\a'
        end
        function __termkyn_corre --on-event fish_preexec
            printf '\e]133;C;cmdline_url=%s\a' (string escape --style=url -- "$argv[1]")
        end
        function __termkyn_termina --on-event fish_postexec
            printf '\e]133;D;%s\a' $status
        end
    end
end
