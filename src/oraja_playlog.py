import bz2, json, pickletools, struct, sys
class Global:
    def __init__(self, module, name):
        self.module, self.name = module, name
class Record:
    def __init__(self): self.state = None
class DType:
    def __init__(self, code): self.code, self.endian = code, '<'
def scalar(dtype, data):
    if type(dtype) is not DType or type(data) is not bytes:
        raise ValueError('invalid numpy scalar')
    codes = {'i1':'b','u1':'B','i2':'h','u2':'H','i4':'i','u4':'I','i8':'q','u8':'Q','f4':'f','f8':'d'}
    code = dtype.code
    if code[:1] in '<>=|': code = code[1:]
    if code not in codes: raise ValueError('unsupported numpy dtype')
    fmt = ('>' if dtype.endian == '>' else '<') + codes[code]
    if len(data) != struct.calcsize(fmt): raise ValueError('invalid numpy scalar size')
    return struct.unpack(fmt, data)[0]
with bz2.open(sys.argv[1], 'rb') as f:
    data = f.read(67108865)
if len(data) > 67108864:
    raise ValueError('playlog is larger than 64 MiB')
stack, memo, mark = [], {}, object()
def popmark():
    i = len(stack) - 1
    while i >= 0 and stack[i] is not mark: i -= 1
    if i < 0: raise ValueError('missing mark')
    result = stack[i+1:]; del stack[i:]
    return result
def global_ref(module, name):
    if (module in ('dataclass', '__main__') and name == 'OneResult') or (module == 'numpy' and name == 'dtype') or (module in ('numpy.core.multiarray', 'numpy._core.multiarray') and name == 'scalar'):
        return Global(module, name)
    raise ValueError('unsupported global: ' + module + '.' + name)
for op, arg, pos in pickletools.genops(data):
    n = op.name
    if len(stack) > 2000000 or len(memo) > 2000000: raise ValueError('playlog is too complex')
    if n in ('PROTO','FRAME'): pass
    elif n == 'MARK': stack.append(mark)
    elif n in ('NONE','NEWTRUE','NEWFALSE'): stack.append({'NONE':None,'NEWTRUE':True,'NEWFALSE':False}[n])
    elif n in ('BININT','BININT1','BININT2','LONG','LONG1','LONG4','INT','BINFLOAT','FLOAT','BINUNICODE','SHORT_BINUNICODE','BINUNICODE8','UNICODE','BINBYTES','SHORT_BINBYTES','BINBYTES8','BYTEARRAY8'): stack.append(arg)
    elif n == 'EMPTY_LIST': stack.append([])
    elif n == 'EMPTY_DICT': stack.append({})
    elif n == 'EMPTY_TUPLE': stack.append(())
    elif n == 'LIST': stack.append(popmark())
    elif n == 'TUPLE': stack.append(tuple(popmark()))
    elif n in ('TUPLE1','TUPLE2','TUPLE3'):
        count = int(n[-1]); values = stack[-count:]; del stack[-count:]; stack.append(tuple(values))
    elif n == 'APPEND':
        value = stack.pop(); stack[-1].append(value)
    elif n == 'APPENDS':
        values = popmark(); stack[-1].extend(values)
    elif n == 'SETITEM':
        value = stack.pop(); key = stack.pop(); stack[-1][key] = value
    elif n == 'SETITEMS':
        values = popmark()
        if len(values) % 2: raise ValueError('invalid dictionary')
        stack[-1].update(zip(values[::2], values[1::2]))
    elif n == 'MEMOIZE': memo[len(memo)] = stack[-1]
    elif n in ('BINPUT','LONG_BINPUT','PUT'): memo[int(arg)] = stack[-1]
    elif n in ('BINGET','LONG_BINGET','GET'): stack.append(memo[int(arg)])
    elif n == 'GLOBAL':
        module, name = arg.split(' ', 1); stack.append(global_ref(module, name))
    elif n == 'STACK_GLOBAL':
        name = stack.pop(); module = stack.pop(); stack.append(global_ref(module, name))
    elif n == 'NEWOBJ':
        args = stack.pop(); cls = stack.pop()
        if type(cls) is not Global or cls.name != 'OneResult' or args != (): raise ValueError('unsupported object')
        stack.append(Record())
    elif n == 'REDUCE':
        args = stack.pop(); fn = stack.pop()
        if type(fn) is not Global or type(args) is not tuple: raise ValueError('unsupported reducer')
        if fn.name == 'dtype' and len(args) >= 1 and type(args[0]) is str: stack.append(DType(args[0]))
        elif fn.name == 'scalar' and len(args) == 2: stack.append(scalar(*args))
        else: raise ValueError('unsupported reducer')
    elif n == 'BUILD':
        state = stack.pop(); obj = stack[-1]
        if type(obj) is Record and type(state) is dict: obj.state = state
        elif type(obj) is DType and type(state) is tuple and len(state) >= 2 and state[1] in ('<','>','=','|'): obj.endian = state[1]
        else: raise ValueError('unsupported object state')
    elif n == 'STOP': break
    else: raise ValueError('unsupported opcode: ' + n)
if len(stack) != 1: raise ValueError('invalid playlog stack')
rows = stack[0]
if type(rows) is not list:
    raise ValueError('playlog root is not a list')
out = []
for r in rows:
    if type(r) is not Record:
        raise ValueError('playlog contains an unsupported record')
    d = r.state
    if type(d) is not dict: raise ValueError('missing record state')
    judge = d.get('judge')
    if type(judge) not in (list, tuple) or len(judge) != 6 or any(type(x) is not int or x < 0 for x in judge):
        raise ValueError('playlog contains unsupported judgments')
    row = {}
    for k in ('title', 'sha256', 'option'):
        v = d.get(k)
        row[k] = v if type(v) is str else ''
    for k in ('date', 'score', 'bp', 'lamp', 'notes'):
        v = d.get(k)
        row[k] = v if type(v) is int else None
    row['judge'] = list(judge)
    out.append(row)
json.dump(out, sys.stdout, ensure_ascii=True, allow_nan=False)
