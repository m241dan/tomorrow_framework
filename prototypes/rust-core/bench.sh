#!/bin/sh
# Prints the median, lowest and highest nanoseconds per message of 7 runs, taking turns so that a busy moment hits every case.
# Build first: cargo build --release, and baseline-asio/build.sh <boost folder>
cd "$(dirname "$0")"
R=target/release/bench
cases() {
cat <<C
small,1thread,100|rust core C++->C++|$R cpp.source - cpp.sink 100 1 400000 8
small,1thread,100|rust core C++->Rust|$R cpp.source - rust.sink 100 1 400000 8
small,1thread,100|rust core Rust->C++|$R rust.source - cpp.sink 100 1 400000 8
small,1thread,100|rust core Rust->Rust|$R rust.source - rust.sink 100 1 400000 8
small,1thread,100|asio as designed|build/asio-gcc sample 0 100 1 400000 8 0
small,1thread,100|asio try first|build/asio-gcc sample 0 100 1 400000 8 1
small,1thread,1|rust core C++->C++|$R cpp.source - cpp.sink 1 1 400000 8
small,1thread,1|rust core C++->Rust|$R cpp.source - rust.sink 1 1 400000 8
small,1thread,1|rust core Rust->C++|$R rust.source - cpp.sink 1 1 400000 8
small,1thread,1|rust core Rust->Rust|$R rust.source - rust.sink 1 1 400000 8
small,1thread,1|asio as designed|build/asio-gcc sample 0 1 1 400000 8 0
small,1thread,1|asio try first|build/asio-gcc sample 0 1 1 400000 8 1
small,2threads,100|rust core C++->C++|$R cpp.source - cpp.sink 100 2 400000 8
small,2threads,100|rust core C++->Rust|$R cpp.source - rust.sink 100 2 400000 8
small,2threads,100|asio as designed|build/asio-gcc sample 0 100 2 20000 8 0
small,2threads,100|asio try first|build/asio-gcc sample 0 100 2 400000 8 1
C
for v in 8 1000; do
  n=200000; [ $v = 1000 ] && n=60000
  for a in cpp rust; do for b in cpp rust; do for how in "" _view; do
    echo "text+$v numbers|rust core $a->$b$how|$R $a.reading_source - $b.reading${how}_sink 100 1 $n $v"
  done; done; done
  echo "text+$v numbers|asio try first|build/asio-gcc reading 0 100 1 $n $v 1"
done
}
cases > build/cases
rm -f build/times
for i in 1 2 3 4 5 6 7; do
  while IFS='|' read -r group name cmd; do echo "$group|$name|$($cmd | cut -d' ' -f1)" >> build/times; done < build/cases
done
awk -F'|' '{k=$1"|"$2; if(!(k in n)) o[++c]=k; v[k,++n[k]]=$3}
END{for(i=1;i<=c;i++){k=o[i];m=n[k];for(a=1;a<=m;a++)for(b=a+1;b<=m;b++)if(v[k,b]+0<v[k,a]+0){t=v[k,a];v[k,a]=v[k,b];v[k,b]=t}
printf "%-22s %-28s %8.0f  (%.0f to %.0f)\n",substr(k,1,index(k,"|")-1),substr(k,index(k,"|")+1),v[k,int((m+1)/2)],v[k,1],v[k,m]}}' build/times
