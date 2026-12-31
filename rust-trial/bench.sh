#!/bin/bash
# bench.sh <books>: generate once, then add+index and search each implementation in its own processes.
cd /tmp/bench
N=$1
[ -d books ] || ./gobench gen /tmp/bench/books $N > gen.json
ADD='{"paths":["/tmp/bench/books/Library","/tmp/bench/books/External drive/Books"]}'
Q=()
for q in '{"query":"the"}' '{"query":"grace"}' '{"query":"faith hope"}' '{"query":"living hope of","mode":"phrase"}' '{"query":"zarephathite"}' '{"query":"beleive"}'; do for i in 1 2 3 4 5; do Q+=(search.query "$q"); done; done
for i in 1 2 3 4 5; do Q+=(search.refs '{"ref":"Rom 8:28"}'); done
for i in 1 2 3 4 5; do Q+=(library.items '{"limit":100}'); done
for impl in gobench gotuned gocsq rust; do
  rm -rf data-$impl; find books -name .glossa-library.json -delete
  echo "$impl $(date +%T)"
  ./$impl run /tmp/bench/data-$impl library.add "$ADD" > $impl.add
  sync
  ./$impl run /tmp/bench/data-$impl search.index '{"wait":true}' search.status '{}' > $impl.index
  sync
  ./$impl run /tmp/bench/data-$impl "${Q[@]}" > $impl.search
  du -sm data-$impl/index data-$impl/library.db > $impl.size
done
echo done
