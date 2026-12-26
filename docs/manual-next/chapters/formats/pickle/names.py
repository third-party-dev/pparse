import pickletools, sys

strings = []
for op, arg, pos in pickletools.genops(open(sys.argv[1], "rb")):
    if op.name == "GLOBAL":
        print(arg)
    elif op.name == "STACK_GLOBAL":        # takes the two texts before it
        print(*strings[-2:])
    elif isinstance(arg, str):
        strings.append(arg)
