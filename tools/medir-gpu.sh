#!/bin/bash
# Uso: tools/medir-gpu.sh <segundos> [pid]
# Mide el % de GPU Intel ocupada (delta de rc6_residency_ms) y, con pid, CPU y RSS del proceso.
set -e
seg=${1:?segundos}; pid=$2
R=$(ls /sys/class/drm/card*/gt/gt0/rc6_residency_ms 2>/dev/null | head -1)
[ -n "$R" ] || { echo "no encuentro rc6_residency_ms" >&2; exit 1; }
hz=$(getconf CLK_TCK)
cpu_de(){ [ -n "$pid" ] && awk '{print $14+$15}' /proc/$pid/stat || echo 0; }
r0=$(cat $R); c0=$(cpu_de); t0=$(date +%s.%N)
sleep "$seg"
r1=$(cat $R); c1=$(cpu_de); t1=$(date +%s.%N)
awk -v r0=$r0 -v r1=$r1 -v t0=$t0 -v t1=$t1 -v c0=$c0 -v c1=$c1 -v hz=$hz -v pid="$pid" 'BEGIN{
  ms=(t1-t0)*1000; gpu=100-(r1-r0)*100/ms; if(gpu<0)gpu=0
  printf "gpu=%.0f%%", gpu
  if(pid!=""){ printf " cpu=%.1f%%", (c1-c0)*100/hz/((t1-t0)) }
  printf "\n" }'
[ -n "$pid" ] && grep VmRSS /proc/$pid/status | awk '{printf "rss=%dMB\n", $2/1024}' || true
