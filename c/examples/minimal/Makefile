# Plain make, no package manager. `make` builds the shared library (and the wasm module when
# clang can target wasm32); `make check` runs it through the C table and checks the messages.
CC ?= cc
CFLAGS ?= -O2 -Wall -Wextra -std=c11
INC = -I../../include

all: libminimal_c.so $(if $(shell command -v clang 2>/dev/null),minimal_c.wasm)

libminimal_c.so: minimal.c
	$(CC) $(CFLAGS) $(INC) -shared -fPIC -fvisibility=hidden -o $@ $<

# The pparse WASM profile (spec/wasm-profile.md): MVP plus sign-ext, nontrapping-fptoint,
# mutable-globals, bulk-memory, multivalue; no imports.
minimal_c.wasm: minimal.c
	clang --target=wasm32 -O2 -nostdlib -Wl,--no-entry -mcpu=mvp -mmutable-globals -msign-ext \
	  -mnontrapping-fptoint -mbulk-memory -mmultivalue $(INC) -o $@ $<

check: libminimal_c.so check.c
	$(CC) $(CFLAGS) $(INC) -o check check.c -ldl
	./check ./libminimal_c.so > out.txt
	@test "$$(nm -D --defined-only libminimal_c.so | grep -c ' T ')" = 1 || { echo "expected exactly one global function"; exit 1; }
	@python3 verify.py out.txt

clean:
	rm -f libminimal_c.so minimal_c.wasm check out.txt

.PHONY: all check clean
