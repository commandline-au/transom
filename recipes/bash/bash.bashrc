# System-wide bash settings for interactive shells (Transom default).
[[ $- != *i* ]] && return
PS1='\[\e[1;36m\]\u@\h\[\e[0m\] \w \$ '
HISTCONTROL=ignoredups
alias ls='ls --color=auto'
alias grep='grep --color=auto'
