# Termkyn: starts zsh as usual and then adds its own.
if [[ -n ${TERMKYN_ZDOTDIR+x} ]]; then
    export ZDOTDIR=$TERMKYN_ZDOTDIR
    unset TERMKYN_ZDOTDIR
else
    unset ZDOTDIR
fi
() {
    local here=$1
    [[ -o interactive && -r $here/termkyn.zsh ]] && source $here/termkyn.zsh
} ${${(%):-%x}:A:h}
[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && source ${ZDOTDIR:-$HOME}/.zshenv
true
