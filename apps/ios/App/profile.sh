#!/bin/bash
# profile.sh <mac tag> <data folder of the simulator>: beside a run of launches, one sample of the app from each launch's GO on, 3 ms apart
# for 10 s, named by the launch's place and motion. Ends when its stop file stands or after 15 minutes.
tag=$1 data=$2 out=$3; mkdir -p "$out"; seen=""; end=$((SECONDS + 900)); n=0
while [ ! -e "$out/stop" ] && [ $SECONDS -lt $end ]; do
  pid=$(pgrep -x Windmill | while read -r p; do ps -o command= -p "$p" | grep -q -- "-probe-place" && echo "$p"; done | tail -1)
  if [ -n "$pid" ] && [ "$pid" != "$seen" ]; then
    words=$(ps -ww -o command= -p "$pid"); log=$(sed -E 's/.*-probe-log ([^ ]+).*/\1/' <<< "$words"); motion=$(sed -E 's/.*-probe-motion ([^ ]+).*/\1/' <<< "$words")
    place=$(sed -E 's/.*-probe-place ([^ ]+).*/\1/' <<< "$words")
    if grep -q "^GO" "$log" 2> /dev/null; then
      seen=$pid; n=$((n + 1)); sample "$pid" 10 3 -mayDie -file "$out/$tag-$place-$motion-$n.txt" > /dev/null 2>&1
    fi
  fi
  sleep 0.1
done
