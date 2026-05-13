#!/usr/bin/env bash

if ! command -v surfpool &> /dev/null; then
    echo 'surfpool not installed. Installing...'
	curl -sL https://run.surfpool.run/ | bash
	source ~/.bashrc
	echo adding surfpool path $HOME/.local/bin to $GITHUB_PATH
	echo $HOME/.local/bin >> $GITHUB_PATH
fi
