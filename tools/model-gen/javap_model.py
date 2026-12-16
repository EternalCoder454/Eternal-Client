#!/usr/bin/env python3
"""Reads a vanilla model's layer and animations from the game's bytecode.

Vanilla builds entity models in code (`createBodyLayer`: CubeListBuilder,
PartPose, addOrReplaceChild) and keyframe animations as static
AnimationDefinitions. This runs that straight-line bytecode, as `javap -c`
prints it, on a small symbolic stack and prints the result as JSON, or as an
`eternal-models` Rust function.

  javap_model.py layer <Class> <method> [--deform g] [--rust name]
  javap_model.py anims <Class>            # keyframe JSON (rigs/keyframes)

Needs the 26.4 client jar (ETERNAL_CLIENT_JAR) and a JDK's javap
(ETERNAL_JAVAP); defaults are the dev machine's paths.
"""
import json, math, os, re, subprocess, sys

JAR = os.environ.get("ETERNAL_CLIENT_JAR", os.path.expanduser(
    "~/.var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/libraries/"
    "com/mojang/minecraft/26.4/minecraft-26.4-client.jar"))
JAVAP = os.environ.get("ETERNAL_JAVAP", os.path.expanduser("~/.cache/eternal-dev/jdk/bin/javap"))

_classes = {}
_supers = {}

def superclass(cls):
    if cls not in _supers:
        out = subprocess.run([JAVAP, "-cp", JAR, "-p", cls.replace("/", ".")],
                             capture_output=True, text=True, check=True).stdout
        line = next(l for l in out.splitlines() if " class " in f" {l}")
        while "<" in line:
            # Generic parameters name bounds with `extends` too.
            line = re.sub(r"<[^<>]*>", "", line)
        m = re.search(r"class \S+ extends ([\w.$]+)", line)
        _supers[cls] = m.group(1).replace(".", "/") if m else None
        if _supers[cls] is None:
            raise SystemExit(f"{cls} has no superclass with the method")
    return _supers[cls]

def disassemble(cls):
    """{method name: [(offset, op, args, comment)]}, every overload under
    `name(descriptor)` and the last one also under `name`."""
    if cls in _classes:
        return _classes[cls]
    out = subprocess.run([JAVAP, "-cp", JAR, "-c", "-p", "-s", cls.replace("/", ".")],
                         capture_output=True, text=True, check=True).stdout
    methods, cur, name, desc = {}, None, None, None
    for line in out.splitlines():
        if line.strip() == "static {};":
            name, cur, desc = "<clinit>", None, None
            continue
        m = re.match(r"^  (?:[\w$.<>\[\], ]+ )?([\w$<>]+)\(.*\);?$", line)
        if m and not line.startswith("    "):
            name, cur, desc = m.group(1), None, None
            continue
        m = re.match(r"^    descriptor: (.*)$", line)
        if m:
            desc = m.group(1)
            continue
        if line.strip() == "Code:" and name:
            cur = []
            methods[f"{name}{desc}"] = cur
            methods[name] = cur
            continue
        m = re.match(r"^\s+(\d+): (\w+)\s*([^/]*?)\s*(?://\s*(.*))?$", line)
        if m and cur is not None:
            cur.append((int(m.group(1)), m.group(2), m.group(3).strip(), (m.group(4) or "").strip()))
    _classes[cls] = methods
    return methods

class Obj:
    def __init__(self, kind, **kw):
        self.kind = kind
        self.__dict__.update(kw)

def part(name):
    return Obj("part", name=name, cubes=[], pose=None, children={})

def member(comment):
    # "Method a/b/C.name:(desc)R" or "Field a/b/C.NAME:LType;"
    m = re.match(r"(?:Method|Field|InterfaceMethod) (?:([\w/$]+)\.)?\"?([\w$<>]+)\"?:(.*)", comment)
    return (m.group(1), m.group(2), m.group(3)) if m else (None, None, None)

def nargs(desc):
    inner = desc[desc.index("(") + 1:desc.index(")")]
    return len(re.findall(r"\[*(?:L[^;]+;|[ZBCSIJFD])", inner))

def run(cls, method, args=(), depth=0):
    code = disassemble(cls)[method]
    by_off = {off: i for i, (off, *_) in enumerate(code)}
    stack, local = [], dict(enumerate(args))
    i = 0
    while i < len(code):
        off, op, arg, com = code[i]
        i += 1
        def pop(n=1):
            vals = stack[-n:] if n else []
            del stack[len(stack) - n:]
            return vals
        if op in ("aload", "iload", "fload", "dload", "lload") or re.match(r"[aifld]load_\d", op):
            stack.append(local.get(int(arg) if arg else int(op.split("_")[1])))
        elif op in ("astore", "istore", "fstore", "dstore", "lstore") or re.match(r"[aifld]store_\d", op):
            local[int(arg) if arg else int(op.split("_")[1])] = stack.pop()
        elif op.startswith("fconst_"):
            stack.append(float(op[-1]))
        elif op.startswith("dconst_"):
            stack.append(float(op[-1]))
        elif op.startswith("iconst_"):
            stack.append(-1 if op.endswith("m1") else int(op[-1]))
        elif op in ("bipush", "sipush"):
            stack.append(int(arg))
        elif op in ("ldc", "ldc_w", "ldc2_w"):
            m = re.match(r"(float|int|double|long|String) (.*)", com)
            t, v = m.group(1), m.group(2)
            stack.append(v if t == "String" else float(v.rstrip("fdlL")) if t in ("float", "double") else int(v.rstrip("lL")))
        elif op in ("i2f", "f2d", "d2f", "i2d", "f2i", "d2i"):
            v = stack.pop()
            stack.append(int(v) if op.endswith("2i") else float(v))
        elif op in ("fneg", "dneg", "ineg"):
            stack.append(-stack.pop())
        elif op[1:] in ("add", "sub", "mul", "div", "rem") and op[0] in "fdil":
            b, a = stack.pop(), stack.pop()
            kind = op[1:]
            if kind == "add":
                r = a + b
            elif kind == "sub":
                r = a - b
            elif kind == "mul":
                r = a * b
            elif kind == "div":
                r = a / b if op[0] in "fd" else int(a / b)
            else:
                r = math.fmod(a, b)
            stack.append(r)
        elif op == "iinc":
            n, d = (int(x) for x in arg.split(","))
            local[n] += d
        elif op.startswith("if_icmp") or op in ("ifeq", "ifne", "iflt", "ifge", "ifgt", "ifle"):
            if op.startswith("if_icmp"):
                b, a = stack.pop(), stack.pop()
                cond = op[7:]
            else:
                a, b, cond = stack.pop(), 0, op[2:]
            take = {"eq": a == b, "ne": a != b, "lt": a < b, "ge": a >= b, "gt": a > b, "le": a <= b}[cond]
            if take:
                i = by_off[int(arg)]
        elif op == "goto":
            i = by_off[int(arg)]
        elif op == "dup":
            stack.append(stack[-1])
        elif op == "pop":
            stack.pop()
        elif op == "checkcast":
            pass
        elif op in ("areturn", "freturn", "ireturn"):
            return stack.pop()
        elif op == "return":
            return None
        elif op == "new":
            stack.append(Obj("new", cls=com.split()[-1]))
        elif op in ("anewarray", "newarray"):
            n = stack.pop()
            stack.append([None] * n)
        elif op in ("aastore", "fastore", "iastore"):
            v, idx, arr = stack.pop(), stack.pop(), stack.pop()
            arr[idx] = v
        elif op == "getstatic":
            owner, name, _ = member(com)
            if owner and owner.endswith("CubeDeformation") and name == "NONE":
                stack.append(Obj("deform", grow=(0.0, 0.0, 0.0)))
            elif owner and owner.endswith("PartPose") and name == "ZERO":
                stack.append(dict(offset=[0, 0, 0], rotation=[0, 0, 0], scale=[1, 1, 1]))
            else:
                stack.append(Obj("static", owner=owner, name=name))
        elif op == "putstatic":
            owner, name, _ = member(com)
            STATICS[name] = stack.pop()
        elif op == "invokedynamic":
            # String concatenation: "prefix" + n; the recipe isn't printed by
            # -c, so the pieces are joined in order.
            m = re.search(r":\((.*?)\)", com)
            n = len(re.findall(r"\[*(?:L[^;]+;|[ZBCSIJFD])", m.group(1))) if m else 0
            stack.append("".join(str(int(x) if isinstance(x, float) and x.is_integer() else x) for x in pop(n)))
        elif op.startswith("invoke"):
            owner, name, desc = member(com)
            owner = owner or cls
            n = nargs(desc)
            a = pop(n)
            this = stack.pop() if op != "invokestatic" else None
            r = call(owner, name, desc, this, a, depth)
            if not desc.endswith(")V"):
                stack.append(r)
        else:
            raise SystemExit(f"{cls}.{method} @{off}: unhandled {op} {arg} {com}")
    return None

STATICS = {}

def call(owner, name, desc, this, a, depth):
    short = owner.split("/")[-1]
    if name == "<init>":
        if this.cls.endswith("CubeDeformation"):
            this.kind, this.grow = "deform", (a[0], a[0], a[0]) if len(a) == 1 else tuple(a)
        elif this.cls.endswith("MeshDefinition"):
            this.kind, this.root = "mesh", part("root")
        elif this.cls.endswith("Keyframe"):
            this.kind, this.t, this.v, this.interp = "keyframe", a[0], a[1], a[2]
        elif this.cls.endswith("AnimationChannel"):
            this.kind, this.target, this.frames = "channel", a[0], a[1]
        else:
            this.kind, this.args = this.cls, a
        return None
    if short == "MeshDefinition" and name == "getRoot":
        return this.root
    if short == "CubeListBuilder":
        if name == "create":
            return Obj("cubes", list=[], uv=(0, 0), mirror=False)
        if name == "texOffs":
            this.uv = (a[0], a[1]); return this
        if name == "mirror":
            this.mirror = bool(a[0]) if a else True; return this
        if name == "addBox":
            vals = [x for x in a if isinstance(x, (int, float)) and not isinstance(x, bool)]
            if isinstance(a[0], str):
                vals = vals[:6]
            grow = next((x.grow for x in a if isinstance(x, Obj) and x.kind == "deform"), (0, 0, 0))
            mirror = this.mirror
            if a and isinstance(a[-1], bool):
                mirror = a[-1]
            if len(a) >= 9 and isinstance(a[6], Obj) and isinstance(a[7], (int, float)):
                raise SystemExit("addBox with texture scale is not handled")
            this.list.append(dict(uv=this.uv, origin=vals[0:3], size=vals[3:6], grow=grow, mirror=mirror))
            return this
    if short == "CubeDeformation":
        if name == "extend":
            g = a if len(a) == 3 else (a[0],) * 3
            return Obj("deform", grow=tuple(x + y for x, y in zip(this.grow, g)))
    if short == "PartPose":
        if name == "offset":
            return dict(offset=a, rotation=[0, 0, 0], scale=[1, 1, 1])
        if name == "offsetAndRotation":
            return dict(offset=a[0:3], rotation=a[3:6], scale=[1, 1, 1])
        if name == "rotation":
            return dict(offset=[0, 0, 0], rotation=a, scale=[1, 1, 1])
        if name == "withScale":
            return dict(this, scale=[a[0]] * 3)
        if name == "translated":
            return dict(this, offset=[x + y for x, y in zip(this["offset"], a)])
    if short == "PartDefinition":
        if name == "addOrReplaceChild":
            # A replaced part's children carry over to the new one.
            child = part(a[0])
            child.cubes = a[1].list if isinstance(a[1], Obj) else []
            child.pose = a[2]
            old = this.children.get(a[0])
            if old is not None:
                child.children.update(old.children)
            this.children[a[0]] = child
            return child
        if name == "getChild":
            return this.children[a[0]]
        if name == "clearChild":
            return clear(this, a[0])
        if name == "clearRecursively":
            for key in list(this.children):
                call(owner, "clearRecursively", desc, clear(this, key), [], depth)
            return this
        if name in ("retainPartsAndChildren", "retainExactParts"):
            keep = a[0]
            for key in list(this.children):
                if key in keep:
                    if name == "retainExactParts":
                        call(owner, "clearRecursively", desc, this.children[key], [], depth)
                    continue
                call(owner, name, desc, clear(this, key), [keep], depth)
            return None
    if short == "LayerDefinition" and name == "create":
        return Obj("layer", mesh=a[0], w=a[1], h=a[2], transform=None)
    if short == "LayerDefinition" and name == "apply":
        this.transform = a[0]; return this
    if short == "MeshTransformer" and name == "scaling":
        return Obj("transform", scale=a[0])
    if short == "KeyframeAnimations" and name in ("degreeVec", "posVec", "scaleVec"):
        return Obj("vec", kind_=name, v=a)
    if short == "AnimationDefinition$Builder":
        if name == "withLength":
            return Obj("anim", length=a[0], looping=False, channels=[])
        if name == "looping":
            this.looping = True; return this
        if name == "addAnimation":
            this.channels.append((a[0], a[1])); return this
        if name == "build":
            return this
    if short == "Vector3fc" or short == "Vector3f":
        pass
    if owner.startswith("net/minecraft/"):
        # A helper of the game's own: run it.
        if depth > 8:
            raise SystemExit(f"too deep at {owner}.{name}")
        while True:
            methods = disassemble(owner)
            key = f"{name}{desc}" if f"{name}{desc}" in methods else name
            if key in methods:
                break
            owner = superclass(owner)
        args = ([this] if this is not None else []) + list(a)
        return run(owner, key, args, depth + 1)
    if owner == "java/util/Set" and name == "of":
        return set(a)
    if owner == "java/lang/Math" or owner == "java/lang/StrictMath":
        return getattr(math, name)(*a)
    if owner == "java/lang/Float" and name == "valueOf":
        return a[0]
    raise SystemExit(f"unhandled call {owner}.{name}{desc}")

def clear(parent, key):
    """`PartDefinition.clearChild`: the part without cubes, pose and children
    kept."""
    old = parent.children[key]
    child = part(key)
    child.pose = old.pose
    child.children.update(old.children)
    parent.children[key] = child
    return child

def tree_json(p):
    pose = p.pose or dict(offset=[0, 0, 0], rotation=[0, 0, 0], scale=[1, 1, 1])
    return dict(name=p.name, pose=pose, cubes=p.cubes,
                children=[tree_json(c) for c in p.children.values()])

def f(x):
    s = repr(float(x))
    return s if "e" not in s else f"{x:.7f}"

def rust(fn_name, layer, comment):
    """The layer as an `eternal-models` function: parts flattened parents
    first, each with its parent's index."""
    parts = []
    def walk(p, parent):
        idx = len(parts)
        parts.append((p, parent))
        for c in p.children.values():
            walk(c, idx if p is not layer.mesh.root else None)
    for c in layer.mesh.root.children.values():
        walk(c, None)
    lines = [f"/// {comment}", f"pub fn {fn_name}() -> BakedEntityModel {{", "    let parts = vec!["]
    for p, parent in parts:
        pose = p.pose or dict(offset=[0, 0, 0], rotation=[0, 0, 0], scale=[1, 1, 1])
        if pose.get("scale", [1, 1, 1]) != [1, 1, 1]:
            raise SystemExit(f"{p.name}: scaled part poses are not handled")
        cubes = []
        for c in p.cubes:
            g = c["grow"]
            if not (g[0] == g[1] == g[2]):
                raise SystemExit(f"{p.name}: uneven CubeDeformation {g}")
            e = (f"vbox(({c['uv'][0]}, {c['uv'][1]}), ({', '.join(f(v) for v in c['origin'])}), "
                 f"({', '.join(f(v) for v in c['size'])}))")
            if g[0]:
                e = f"deformed({e}, {f(g[0])})"
            if c["mirror"]:
                e = f"mirrored({e})"
            cubes.append(e)
        par = "None" if parent is None else f"Some({parent})"
        e = (f"vpart({json.dumps(p.name)}, {par}, Vec3::new({', '.join(f(v) for v in pose['offset'])}), "
             f"vec![{', '.join(cubes)}])")
        if any(pose["rotation"]):
            e = f"rotated({e}, Vec3::new({', '.join(f(v) for v in pose['rotation'])}))"
        lines.append(f"        {e},")
    lines.append("    ];")
    lines.append(f"    bake_model(parts, {layer.w}, {layer.h})")
    lines.append("}")
    return "\n".join(lines)

def anims_json(cls):
    methods = disassemble(cls)
    run(cls, "<clinit>")
    out = {}
    for name, v in STATICS.items():
        if not (isinstance(v, Obj) and v.kind == "anim"):
            continue
        chans = []
        for part_name, ch in v.channels:
            target = {"POSITION": "position", "ROTATION": "rotation", "SCALE": "scale"}[ch.target.name]
            frames = []
            for k in ch.frames:
                interp = {"LINEAR": "linear", "CATMULLROM": "catmullrom"}[k.interp.name]
                frames.append([round(k.t, 4), *[round(x, 4) for x in k.v.v], interp])
            chans.append(dict(part=part_name, target=target, keyframes=frames))
        out[name.lower()] = dict(length=round(v.length, 4), looping=v.looping, channels=chans)
    return out

if __name__ == "__main__":
    what = sys.argv[1]
    if what == "layer":
        cls, method = sys.argv[2].replace(".", "/"), sys.argv[3]
        args = []
        if "--deform" in sys.argv:
            # The layer method's CubeDeformation argument.
            g = float(sys.argv[sys.argv.index("--deform") + 1])
            args.append(Obj("deform", grow=(g, g, g)))
        while True:
            methods = disassemble(cls)
            keys = [k for k in methods if k.startswith(method + "(")
                    and ("CubeDeformation" in k) == bool(args)] or (
                [method] if method in methods and not args else [])
            if keys:
                method = keys[0]
                break
            cls = superclass(cls)
        layer = run(cls, method, args)
        if "--rust" in sys.argv:
            fn = sys.argv[sys.argv.index("--rust") + 1]
            if layer.transform is not None:
                print(f"// LayerDefinition.apply(MeshTransformer.scaling({layer.transform.scale}))")
            print(rust(fn, layer, f"Vanilla `{cls.split('/')[-1]}.{method.split('(')[0]}`."))
        else:
            print(json.dumps(dict(w=layer.w, h=layer.h,
                                  scale=layer.transform.scale if layer.transform else None,
                                  root=tree_json(layer.mesh.root)), indent=1))
    elif what == "anims":
        print(json.dumps(anims_json(sys.argv[2].replace(".", "/")), indent=1))
