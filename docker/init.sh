#!/bin/sh

cd /app/torrust-actix/target/release

if [ ! -f "config.toml" ]
then
  /usr/local/bin/torrust-actix --create-config
fi

exec /usr/local/bin/torrust-actix