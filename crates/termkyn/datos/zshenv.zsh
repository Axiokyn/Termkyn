# Termkyn: arranca zsh con lo de siempre y después suma lo suyo.
if [[ -n ${TERMKYN_ZDOTDIR+x} ]]; then
    export ZDOTDIR=$TERMKYN_ZDOTDIR
    unset TERMKYN_ZDOTDIR
else
    unset ZDOTDIR
fi
() {
    local aca=$1
    [[ -o interactive && -r $aca/termkyn.zsh ]] && source $aca/termkyn.zsh
} ${${(%):-%x}:A:h}
[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && source ${ZDOTDIR:-$HOME}/.zshenv
true
