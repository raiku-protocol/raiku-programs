#!/usr/bin/env bash

if ! command -v surfpool &> /dev/null; then
    echo 'surfpool not installed. Installing...'
	curl -sL https://run.surfpool.run/ | bash
	source ~/.bashrc
fi
