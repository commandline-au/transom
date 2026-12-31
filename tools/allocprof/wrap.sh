#!/bin/bash
# allocprof: the compositor with the heap profiler loaded
LD_PRELOAD=/run/ap/allocprof.so exec /run/ap/transom-compositor "$@"
