#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
./configure --arch=i386
make CC="gcc -std=gnu11 -mno-sse -mno-sse2 -mno-mmx" x86/realmode.flat x86/taskswitch.flat x86/taskswitch2.flat x86/nx.flat x86/pat.flat x86/jit-apic-irq.flat x86/pgwalk-l2-wp-user.flat x86/pgwalk-l4-jit-alias-user.flat x86/pgwalk-m1-invlpg-largepage.flat x86/pgwalk-m2-pae-pse.flat x86/pgwalk-l3-cr3-pcd.flat x86/pgwalk-jit-alias-jump.flat x86/pgwalk-jit-alias-jcc.flat
