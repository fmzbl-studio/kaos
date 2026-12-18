#!/usr/bin/env bash
# serve.sh — launch the multiverse UI server on :8787 (kills any prior one).
cd "$(dirname "$0")"
if [ -f .server.pid ] && kill -0 "$(cat .server.pid)" 2>/dev/null; then
  kill "$(cat .server.pid)"; sleep 1
fi
nohup python3 refresher.py > /tmp/mv-server.log 2>&1 &
echo $! > .server.pid
sleep 2
curl -s -o /dev/null -w "index:%{http_code} " http://localhost:8787/
curl -s -o /dev/null -w "css:%{http_code} " http://localhost:8787/static/multiverse.css
curl -s -o /dev/null -w "js:%{http_code} " http://localhost:8787/static/api.js
curl -s -o /dev/null -w "summary:%{http_code}\n" http://localhost:8787/api/summary.json
