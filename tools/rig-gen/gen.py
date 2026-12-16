# Writes the generated vanilla rigs (the repetitive ones) into eternal-models/rigs.
# Run: python3 tools/rig-gen/gen.py ; then cargo test -p eternal-models rig::
import json, os
R = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "eternal-models", "rigs")

def write(name, comment, entries):
    with open(os.path.join(R, name + ".jpm"), "w") as f:
        json.dump({"_comment": comment, "animations": [dict(entries)]}, f, indent=2)
        f.write("\n")

# Silverfish: seven segments sway (yaw) and slide (x); three fur layers copy one.
e = []
for i in range(7):
    fm = abs(i - 2)
    e.append((f"var.ph{i}", f"age * 0.9 + {i} * 0.15 * pi"))
    e.append((f"var.y{i}", f"mth_cos(var.ph{i}) * pi * 0.05 * (1 + {fm})"))
    e.append((f"var.x{i}", f"mth_sin(var.ph{i}) * pi * 0.2 * {fm}"))
for i in range(7):
    e += [(f"segment{i}.rx", "0"), (f"segment{i}.ry", f"var.y{i}"), (f"segment{i}.rz", "0"),
          (f"segment{i}.tx", f"var.x{i}")]
for k, (seg, slides) in enumerate([(2, False), (4, True), (1, True)]):
    e += [(f"layer{k}.rx", "0"), (f"layer{k}.ry", f"var.y{seg}"), (f"layer{k}.rz", "0"),
          (f"layer{k}.tx", f"var.x{seg}" if slides else "0")]
write("silverfish", "Vanilla SilverfishModel.setupAnim.", e)

# Endermite: four segments.
e = []
for i in range(4):
    fm = abs(i - 2)
    e += [(f"var.ph{i}", f"age * 0.9 + {i} * 0.15 * pi"),
          (f"segment{i}.rx", "0"),
          (f"segment{i}.ry", f"mth_cos(var.ph{i}) * pi * 0.01 * (1 + {fm})"),
          (f"segment{i}.rz", "0"),
          (f"segment{i}.tx", f"mth_sin(var.ph{i}) * pi * 0.1 * {fm}")]
write("endermite", "Vanilla EndermiteModel.setupAnim.", e)

# Blaze: three rings of four rods circle; each rod moves from where it rests
# (the same formula at age 0, as createBodyLayer places them).
e = [("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)")]
rings = [  # (first rod, base angle now, base angle at rest, radius, y, y phase)
    (0, "age * pi * -0.1", "0 * pi * -0.1", 9, "-2 + mth_cos(({i} * 2 + {t}) * 0.25)"),
    (4, "0.7853982 + age * pi * 0.03", "0.7853982 + 0 * pi * 0.03", 7, "2 + mth_cos(({i} * 2 + {t}) * 0.25)"),
    (8, "0.47123894 + age * pi * -0.05", "0.47123894 + 0 * pi * -0.05", 5, "11 + mth_cos(({i} * 1.5 + {t}) * 0.5)"),
]
for first, now, rest, radius, y in rings:
    for k in range(4):
        i = first + k
        prev = f"var.a{i-1}" if k else None
        e.append((f"var.a{i}", f"{prev} + 1.5707964" if prev else now))
        e.append((f"var.r{i}", f"var.r{i-1} + 1.5707964" if prev else rest))
        e += [(f"part{i}.tx", f"mth_cos(var.a{i}) * {radius} - mth_cos(var.r{i}) * {radius}"),
              (f"part{i}.ty", f"({y.format(i=i, t='age')}) - ({y.format(i=i, t='0')})"),
              (f"part{i}.tz", f"mth_sin(var.a{i}) * {radius} - mth_sin(var.r{i}) * {radius}")]
write("blaze", "Vanilla BlazeModel.setupAnim: the rods' rings turn; each rod is moved from its rest place.", e)

# Tadpole: the tail beats, wider out of water.
write("tadpole", "Vanilla TadpoleModel.setupAnim.", [
    ("tail.rx", "0"),
    ("tail.ry", "-if(is_in_water, 1, 1.5) * 0.25 * mth_sin(0.3 * age)"),
    ("tail.rz", "0"),
])
print("written")

# Squid: every tentacle pitches by the stroke, keeping its fan yaw.
e = []
for i in range(8):
    e += [(f"tentacle{i}.rx", "rig_tentacle_angle"), (f"tentacle{i}.ry", f"tentacle{i}.ry"), (f"tentacle{i}.rz", "0")]
write("squid", "Vanilla SquidModel.setupAnim.", e)

# Magma cube: the eight slices spread as it squishes.
e = [(f"cube{i}.ty", f"-({4 - i}) * max(rig_squish, 0) * 1.7") for i in range(8)]
write("magma_cube", "Vanilla MagmaCubeModel.setupAnim.", e)

# Ghast: tentacles wave; a happy ghast's body shrinks under a body item, and
# its goggles sit down on its face unless ridden.
e = [(f"tentacle{i}.rx", f"0.2 * mth_sin(age * 0.3 + {i}) + 0.4") for i in range(9)]
e += [("body.sx", "if(rig_body_item, 0.9375, 1)"), ("body.sy", "if(rig_body_item, 0.9375, 1)"),
      ("body.sz", "if(rig_body_item, 0.9375, 1)"),
      ("goggles.rx", "if(rig_ridden, goggles.rx, -0.7854)"),
      ("goggles.ty", "if(rig_ridden, 0, -5)")]
write("ghast", "Vanilla GhastModel.animateTentacles, HappyGhastModel and HappyGhastHarnessModel.setupAnim.", e)

# Phantom: the wings flap and the tail bobs.
write("phantom", "Vanilla PhantomModel.setupAnim.", [
    ("var.a", "rig_flap * 7.448451 * (pi / 180)"),
    ("var.wing", "mth_cos(var.a) * 16 * (pi / 180)"),
    ("var.tail", "-(5 + mth_cos(var.a * 2) * 5) * (pi / 180)"),
    ("left_wing_base.rz", "var.wing"), ("left_wing_tip.rz", "var.wing"),
    ("right_wing_base.rz", "-var.wing"), ("right_wing_tip.rz", "-var.wing"),
    ("tail_base.rx", "var.tail"), ("tail_tip.rx", "var.tail"),
])

# Humanoid (players, armour stands' wearers...): head look, arm and leg swing,
# crouching and riding.
C, P = "rig_crouching", "rig_passenger"
write("humanoid", "Vanilla HumanoidModel.setupAnim's walk, crouch and riding pose.", [
    ("head.rx", "torad(rig_head_pitch)"), ("head.ry", "torad(head_yaw)"),
    ("head.ty", f"if({C}, 4.2, 0)"),
    ("body.rx", f"if({C}, 0.5, body.rx)"), ("body.ry", f"if({C}, 0, body.ry)"), ("body.rz", f"if({C}, 0, body.rz)"),
    ("body.ty", f"if({C}, 3.2, 0)"),
    ("right_arm.rx", f"cos(limb_swing * 0.6662 + pi) * 2 * rig_limb_speed * 0.5 + if({C}, 0.4, 0) + if({P}, -0.62831855, 0)"),
    ("right_arm.ry", "0"), ("right_arm.rz", "0"), ("right_arm.ty", f"if({C}, 3.2, 0)"),
    ("left_arm.rx", f"cos(limb_swing * 0.6662) * 2 * rig_limb_speed * 0.5 + if({C}, 0.4, 0) + if({P}, -0.62831855, 0)"),
    ("left_arm.ry", "0"), ("left_arm.rz", "0"), ("left_arm.ty", f"if({C}, 3.2, 0)"),
    ("right_leg.rx", f"if({P}, -1.4137167, cos(limb_swing * 0.6662) * 1.4 * rig_limb_speed)"),
    ("right_leg.ry", f"if({P}, 0.31415927, 0)"), ("right_leg.rz", f"if({P}, 0.07853982, 0)"),
    ("right_leg.tz", f"if({C}, 4, 0)"),
    ("left_leg.rx", f"if({P}, -1.4137167, cos(limb_swing * 0.6662 + pi) * 1.4 * rig_limb_speed)"),
    ("left_leg.ry", f"if({P}, -0.31415927, 0)"), ("left_leg.rz", f"if({P}, -0.07853982, 0)"),
    ("left_leg.tz", f"if({C}, 4, 0)"),
])

BOB = [("var.bxr", "1 * sin(age * 0.067) * 0.05"), ("var.bzr", "1 * (cos(age * 0.09) * 0.05 + 0.05)"),
       ("var.bxl", "-1 * sin(age * 0.067) * 0.05"), ("var.bzl", "-1 * (cos(age * 0.09) * 0.05 + 0.05)")]
LEGS = [("right_leg.rx", "cos(limb_swing * 0.6662) * 1.4 * limb_speed"), ("right_leg.ry", "0"), ("right_leg.rz", "0"),
        ("left_leg.rx", "cos(limb_swing * 0.6662 + pi) * 1.4 * limb_speed"), ("left_leg.ry", "0"), ("left_leg.rz", "0")]

# Zombie: arms held out (raised when it has nothing in hand), the attack
# swing, and AnimationUtils.bobArms.
write("zombie", "Vanilla AbstractZombieModel.setupAnim (AnimationUtils.animateZombieArms, bobArms).", [
    ("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)"),
    ("var.drop", "if(rig_raise_arms, -pi / if(rig_aggressive, 1.5, 2.25), 0)"),
    ("var.ay", "if(rig_raise_arms, 1, -1) * mth_sin(rig_attack * pi)"),
    ("var.ax", "mth_sin((1 - (1 - rig_attack) * (1 - rig_attack)) * pi)"),
    ("var.xr", "var.drop + var.ay * 1.2 - var.ax * 0.4"),
    ("var.yr", "0.1 - var.ay * 0.6"),
    ("var.side", "if(rig_raise_arms, 1, -1)"),
    *BOB,
    ("right_arm.rx", "var.xr + var.bxr"), ("right_arm.ry", "-var.side * var.yr + 0"), ("right_arm.rz", "0 + var.bzr"),
    ("left_arm.rx", "var.xr + var.bxl"), ("left_arm.ry", "var.side * var.yr + 0"), ("left_arm.rz", "0 + var.bzl"),
    *LEGS,
])

# Skeleton: bow drawn at the target, melee swing, or walking; then bobArms.
write("skeleton", "Vanilla SkeletonModel.setupAnim (poseRightArm BOW_AND_ARROW, the melee swing, bobArms).", [
    ("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)"),
    ("var.hx", "torad(head_pitch)"), ("var.hy", "torad(head_yaw)"),
    ("var.s2", "sin(rig_attack * pi)"),
    ("var.s", "sin((1 - (1 - rig_attack) * (1 - rig_attack)) * pi)"),
    ("var.mx", "-(pi / 2) - (var.s2 * 1.2 - var.s * 0.4)"),
    ("var.my", "0.1 - var.s2 * 0.6"),
    ("var.bow", "rig_aggressive && rig_holding_bow"),
    *BOB,
    ("right_arm.rx", "if(var.bow, -(pi / 2) + var.hx, rig_aggressive, var.mx, cos(limb_swing * 0.6662 + pi) * limb_speed) + var.bxr"),
    ("right_arm.ry", "if(var.bow, -0.1 + var.hy, rig_aggressive, -var.my, 0) + 0"),
    ("right_arm.rz", "0 + var.bzr"),
    ("left_arm.rx", "if(var.bow, -(pi / 2) + var.hx, rig_aggressive, var.mx, cos(limb_swing * 0.6662) * limb_speed) + var.bxl"),
    ("left_arm.ry", "if(var.bow, 0.1 + var.hy + 0.4, rig_aggressive, var.my, 0) + 0"),
    ("left_arm.rz", "0 + var.bzl"),
    *LEGS,
])

HEAD = [("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)")]

# Villager: legs swing at half a mob's; an unhappy one shakes its head, looking down.
write("villager", "Vanilla VillagerModel.setupAnim.", [
    ("head.rx", "if(rig_unhappy, 0.4, torad(head_pitch))"), ("head.ry", "torad(head_yaw)"),
    ("head.rz", "if(rig_unhappy, 0.3 * sin(0.45 * age), 0)"),
    ("right_leg.rx", "cos(limb_swing * 0.6662) * 1.4 * limb_speed * 0.5"), ("right_leg.ry", "0"), ("right_leg.rz", "0"),
    ("left_leg.rx", "cos(limb_swing * 0.6662 + pi) * 1.4 * limb_speed * 0.5"), ("left_leg.ry", "0"), ("left_leg.rz", "0"),
])

# Enderman: clamped limb swing, bobbing arms, arms forward when carrying a
# block, and the creepy (angry) head raised out of its hat.
write("enderman", "Vanilla EndermanModel.setupAnim.", [
    *HEAD,
    ("head.ty", "if(rig_creepy, -5, 0)"), ("hat.ty", "if(rig_creepy, 5, 0)"),
    ("var.sw", "cos(limb_swing * 0.6662)"),
    ("var.bx", "sin(age * 0.067) * 0.05"), ("var.bz", "cos(age * 0.09) * 0.05 + 0.05"),
    ("var.ax", "clamp((var.bx - var.sw * limb_speed) * 0.5, -0.4, 0.4)"),
    ("var.lx", "clamp(var.sw * 1.4 * limb_speed * 0.5, -0.4, 0.4)"),
    ("right_arm.rx", "if(rig_carrying, -0.5, var.ax)"), ("right_arm.ry", "0"),
    ("right_arm.rz", "if(rig_carrying, 0.05, var.bz)"),
    ("left_arm.rx", "if(rig_carrying, -0.5, -var.ax)"), ("left_arm.ry", "0"),
    ("left_arm.rz", "if(rig_carrying, -0.05, -var.bz)"),
    ("right_leg.rx", "var.lx"), ("right_leg.ry", "0.005"), ("right_leg.rz", "0.005"),
    ("left_leg.rx", "-var.lx"), ("left_leg.ry", "-0.005"), ("left_leg.rz", "-0.005"),
])

def tri(x, p):  # Vanilla Mth.triangleWave, with Java's truncating %.
    return f"((abs(rem({x}, {p}) - {p} * 0.5) - {p} * 0.25) / ({p} * 0.25))"

# Iron golem: triangle-wave walk, the punch, and holding out a flower.
write("iron_golem", "Vanilla IronGolemModel.setupAnim.", [
    *HEAD,
    ("var.sw", tri("limb_swing", 13)),
    ("var.punch", f"-2 + 1.5 * {tri('rig_attack_ticks', 10)}"),
    ("right_arm.rx", f"if(rig_attack_ticks > 0, var.punch, rig_offer_flower > 0, -0.8 + 0.025 * {tri('rig_offer_flower', 70)}, (-0.2 + 1.5 * var.sw) * limb_speed)"),
    ("right_arm.ry", "0"), ("right_arm.rz", "0"),
    ("left_arm.rx", "if(rig_attack_ticks > 0, var.punch, rig_offer_flower > 0, 0, (-0.2 - 1.5 * var.sw) * limb_speed)"),
    ("left_arm.ry", "0"), ("left_arm.rz", "0"),
    ("right_leg.rx", "-1.5 * var.sw * limb_speed"), ("right_leg.ry", "0"), ("right_leg.rz", "0"),
    ("left_leg.rx", "1.5 * var.sw * limb_speed"), ("left_leg.ry", "0"), ("left_leg.rz", "0"),
])

# Snow golem: the upper body turns a quarter of the head yaw, carrying the
# arms round (rest pivots (5, 6, 1) and (-5, 6, -1)).
write("snow_golem", "Vanilla SnowGolemModel.setupAnim.", [
    *HEAD,
    ("var.by", "torad(head_yaw) * 0.25"),
    ("upper_body.rx", "0"), ("upper_body.ry", "var.by"), ("upper_body.rz", "0"),
    ("left_arm.rx", "left_arm.rx"), ("left_arm.ry", "var.by"), ("left_arm.rz", "left_arm.rz"),
    ("left_arm.tx", "cos(var.by) * 5 - 5"), ("left_arm.ty", "0"), ("left_arm.tz", "-sin(var.by) * 5 - 1"),
    ("right_arm.rx", "right_arm.rx"), ("right_arm.ry", "var.by + pi"), ("right_arm.rz", "right_arm.rz"),
    ("right_arm.tx", "-cos(var.by) * 5 + 5"), ("right_arm.ty", "0"), ("right_arm.tz", "sin(var.by) * 5 + 1"),
])

# Dolphin: the body looks; swimming, it dips and the tail beats.
write("dolphin", "Vanilla DolphinModel.setupAnim.", [
    ("var.beat", "cos(age * 0.3)"),
    ("body.rx", "torad(head_pitch) + if(rig_moving, -0.05 - 0.05 * var.beat, 0)"),
    ("body.ry", "torad(head_yaw)"), ("body.rz", "0"),
    ("tail.rx", "if(rig_moving, -0.1 * var.beat, tail.rx)"),
    ("tail_fin.rx", "if(rig_moving, -0.2 * var.beat, tail_fin.rx)"),
])

# Fish: the tail wags (harder out of water); a pufferfish flaps its fins.
e = [("var.amp", "if(is_in_water, 1, 1.5)"),
     ("var.a", "if(is_in_water, 1, 1.3)"), ("var.ang", "if(is_in_water, 1, 1.7)"),
     ("var.fin", "sin(age * 0.2)")]
for t in ["tail_fin", "tail"]:
    e += [(f"{t}.rx", "0"), (f"{t}.ry", "-var.amp * 0.45 * sin(0.6 * age)"), (f"{t}.rz", "0")]
e += [("body_back.rx", "0"), ("body_back.ry", "-var.a * 0.25 * sin(var.ang * 0.6 * age)"), ("body_back.rz", "0")]
for fin, sign in [("right_fin", "-"), ("right_blue_fin", "-"), ("left_fin", ""), ("left_blue_fin", "")]:
    z = "-0.2 + 0.4 * var.fin" if sign == "-" else "0.2 - 0.4 * var.fin"
    e += [(f"{fin}.rx", f"if(rig_pufferfish, 0, {fin}.rx)"), (f"{fin}.ry", f"if(rig_pufferfish, 0, {fin}.ry)"),
          (f"{fin}.rz", f"if(rig_pufferfish, {z}, {fin}.rz)")]
write("fish", "Vanilla CodModel, SalmonModel, TropicalFishModel and PufferfishModel.setupAnim.", e)

# Hoglin (and zoglin): ears flap with the walk, the head butts, legs swing.
write("hoglin", "Vanilla HoglinModel.setupAnim.", [
    ("var.swing", "limb_speed * mth_sin(limb_swing)"),
    ("right_ear.rz", "-0.6981317 - var.swing"), ("left_ear.rz", "0.6981317 + var.swing"),
    ("var.butt", "1 - abs(10 - 2 * floor(rig_attack_ticks)) / 10"),
    ("head.ry", "torad(head_yaw)"),
    ("head.rx", "0.87266463 + var.butt * (-0.34906584 - 0.87266463)"),
    ("head.ty", "if(is_child, var.butt * 2.5, 0)"),
    ("var.r", "mth_cos(limb_swing) * 1.2 * limb_speed"),
    ("var.l", "mth_cos(limb_swing + pi) * 1.2 * limb_speed"),
    ("right_front_leg.rx", "var.r"), ("left_front_leg.rx", "var.l"),
    ("right_hind_leg.rx", "var.l"), ("left_hind_leg.rx", "var.r"),
])

# Wither: the side heads look at their own targets, the ribcage and tail
# breathe (the tail hangs off the ribcage's end), the centre head looks.
write("wither", "Vanilla WitherBossModel.setupAnim.", [
    ("right_head.rx", "torad(rig_side_pitch_right)"), ("right_head.ry", "torad(rig_side_yaw_right)"), ("right_head.rz", "0"),
    ("left_head.rx", "torad(rig_side_pitch_left)"), ("left_head.ry", "torad(rig_side_yaw_left)"), ("left_head.rz", "0"),
    ("var.breath", "mth_cos(age * 0.1)"),
    ("var.rib", "(0.065 + 0.05 * var.breath) * pi"),
    ("ribcage.rx", "var.rib"), ("ribcage.ry", "0"), ("ribcage.rz", "0"),
    ("tail.rx", "(0.265 + 0.1 * var.breath) * pi"), ("tail.ry", "0"), ("tail.rz", "0"),
    ("tail.tx", "0"),
    ("tail.ty", "(6.9 + mth_cos(var.rib) * 10) - (6.9 + mth_cos(0.20420352) * 10)"),
    ("tail.tz", "(-0.5 + mth_sin(var.rib) * 10) - (-0.5 + mth_sin(0.20420352) * 10)"),
    ("center_head.rx", "torad(head_pitch)"), ("center_head.ry", "torad(head_yaw)"), ("center_head.rz", "0"),
])

LEG = "cos(limb_swing * 0.6662{}) * 1.4 * limb_speed"
QUAD_LEGS = [("right_hind_leg.rx", LEG.format("")), ("left_hind_leg.rx", LEG.format(" + pi")),
             ("right_front_leg.rx", LEG.format(" + pi")), ("left_front_leg.rx", LEG.format(""))]

# Goat: the quadruped walk; ramming (or a baby) holds the head down; a lost
# horn is hidden.
write("goat", "Vanilla GoatModel and BabyGoatModel.setupAnim over QuadrupedModel's.", [
    ("head.rx", "if(rig_ram != 0, rig_ram, is_child, 0.3926991, torad(head_pitch))"),
    ("head.ry", "torad(head_yaw)"),
    *QUAD_LEGS,
    *[(f"{h}_horn.s{a}", f"if(rig_{h}_horn, 1, 0)") for h in ["left", "right"] for a in "xyz"],
])

# Polar bear: the quadruped walk, rearing up on its hind legs as it stands.
write("polar_bear", "Vanilla PolarBearModel.setupAnim over QuadrupedModel's.", [
    ("var.s", "rig_stand * rig_stand"), ("var.age", "if(is_child, 0.5, 1)"),
    ("head.rx", "torad(head_pitch) + var.s * pi * 0.15"), ("head.ry", "torad(head_yaw)"),
    ("head.ty", "-var.s * 24"), ("head.tz", "var.s * 13"),
    ("body.rx", "body.rx + -var.s * pi * 0.35"), ("body.ty", "var.s * var.age * 2"),
    ("right_hind_leg.rx", LEG.format("")), ("left_hind_leg.rx", LEG.format(" + pi")),
    ("right_front_leg.rx", LEG.format(" + pi") + " + -var.s * pi * 0.45"),
    ("left_front_leg.rx", LEG.format("") + " + -var.s * pi * 0.45"),
    *[(f"{s}_front_leg.t{a}", v) for s in ["right", "left"]
      for a, v in [("y", "-var.s * var.age * 20"), ("z", "var.s * var.age * 4")]],
])

# Witch: the villager pose, plus the nose's wobble, lifted while drinking.
write("witch", "Vanilla WitchModel.setupAnim over VillagerModel's.", [
    ("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)"), ("head.rz", "0"),
    ("right_leg.rx", "cos(limb_swing * 0.6662) * 1.4 * limb_speed * 0.5"), ("right_leg.ry", "0"), ("right_leg.rz", "0"),
    ("left_leg.rx", "cos(limb_swing * 0.6662 + pi) * 1.4 * limb_speed * 0.5"), ("left_leg.ry", "0"), ("left_leg.rz", "0"),
    ("nose.rx", "if(rig_holding, -0.9, sin(age * rig_nose_speed) * torad(4.5))"), ("nose.ry", "0"),
    ("nose.rz", "cos(age * rig_nose_speed) * torad(2.5)"),
    ("nose.ty", "if(rig_holding, 3, 0)"), ("nose.tz", "if(rig_holding, -1.5, 0)"),
])

# Arrow: it quivers after it hits.
write("arrow", "Vanilla ArrowModel.setupAnim.", [
    ("root.rz", "root.rz + if(rig_shake > 0, torad(-sin(rig_shake * 3) * rig_shake), 0)"),
])

# Allay: wings flap, it bobs while idle, leans forward flying, holds out its
# arms with an item, and dances (spinning) by a jukebox.
D = "rig_dancing"
write("allay", "Vanilla AllayModel.setupAnim.", [
    ("var.flap", "age * torad(20) + limb_swing"),
    ("var.amount", "cos(var.flap) * pi * 0.15 + limb_speed"),
    ("var.bob", "age * torad(9)"),
    ("var.flying", "min(limb_speed / 0.3, 1)"), ("var.idle", "1 - var.flying"),
    ("var.dance", "age * torad(8) + limb_speed"), ("var.unspun", "1 - rig_spin_progress"),
    ("var.hold", "rig_holding_progress"),
    ("root.rx", "0"),
    ("root.ry", f"if({D} && rig_spinning, pi * 4 * rig_spin_progress, 0)"),
    ("root.rz", f"if({D}, cos(var.dance) * torad(16) * var.unspun, 0)"),
    ("root.ty", "cos(var.bob) * 0.25 * var.idle"),
    ("head.rx", f"if({D}, 0, torad(head_pitch))"),
    ("head.ry", f"if({D}, cos(var.dance) * torad(30) * var.unspun, torad(head_yaw))"),
    ("head.rz", f"if({D}, cos(var.dance) * torad(14) * var.unspun, 0)"),
    ("body.rx", "var.flying * (pi / 4)"), ("body.ry", "0"), ("body.rz", "0"),
    ("var.wing", "0.43633232 * var.idle"),
    ("right_wing.rx", "var.wing"), ("right_wing.ry", "-(pi / 4) + var.amount"), ("right_wing.rz", "0"),
    ("left_wing.rx", "var.wing"), ("left_wing.ry", "(pi / 4) - var.amount"), ("left_wing.rz", "0"),
    ("var.arm", "var.hold * lerp(var.flying, -(pi / 3), -1.134464)"),
    ("var.armbob", "0.43633232 - cos(var.bob + 4.712389) * pi * 0.075 * var.idle * (1 - var.hold)"),
    ("right_arm.rx", "var.arm"), ("right_arm.ry", "0.27925268 * var.hold"), ("right_arm.rz", "var.armbob"),
    ("left_arm.rx", "var.arm"), ("left_arm.ry", "-0.27925268 * var.hold"), ("left_arm.rz", "-var.armbob"),
])

# Boat: each paddle rows with its own timer.
def paddle(t):
    return [f"lerp(clamp((sin(-{t}) + 1) / 2, 0, 1), -(pi / 3), -0.2617994)",
            f"lerp(clamp((sin(-{t} + 1) + 1) / 2, 0, 1), -(pi / 4), pi / 4)"]
l, r = paddle("rig_row_left"), paddle("rig_row_right")
write("boat", "Vanilla BoatModel / RaftModel.setupAnim (animatePaddle).", [
    ("left_paddle.rx", l[0]), ("left_paddle.ry", l[1]), ("left_paddle.rz", "left_paddle.rz"),
    ("right_paddle.rx", r[0]), ("right_paddle.ry", f"pi - {r[1]}"), ("right_paddle.rz", "right_paddle.rz"),
])

# Parrot: rig_parrot_pose is 0 flying, 1 standing, 2 sitting, 3 party.
# Flying and standing bob with the flap; sitting drops onto its legs;
# partying circles and flaps (ParrotModel.prepare, then setupAnim).
LEG_SWING = "cos(limb_swing * 0.6662{}) * 1.4 * limb_speed"
e = [("var.fly", "rig_parrot_pose == 0"), ("var.stand", "rig_parrot_pose == 1"),
     ("var.sit", "rig_parrot_pose == 2"), ("var.party", "rig_parrot_pose == 3"),
     ("var.bob", "if(var.sit || var.party, 0, rig_flap_angle * 0.3)"),
     ("var.sx", "if(var.party, cos(age), 0)"),
     ("var.dy", "if(var.sit, 1.9, var.party, sin(age), var.bob)"),
     ("head.rx", "if(var.party, 0, torad(head_pitch))"),
     ("head.ry", "if(var.party, 0, torad(head_yaw))"),
     ("head.rz", "if(var.party, sin(age) * 0.4, head.rz)"),
     ("tail.rx", "tail.rx + if(var.sit, 0.5235988, 0) + if(var.sit || var.party, 0, cos(limb_swing * 0.6662) * 0.3 * limb_speed)"),
     ("left_wing.rz", "if(var.sit, -0.0873, -0.0873 - rig_flap_angle)"),
     ("right_wing.rz", "if(var.sit, 0.0873, 0.0873 + rig_flap_angle)")]
for p in ["head", "body", "tail", "left_wing", "right_wing"]:
    e += [(f"{p}.tx", "var.sx"), (f"{p}.ty", "var.dy")]
for side, phase, z in [("left", "", "-0.34906584"), ("right", " + pi", "0.34906584")]:
    e += [(f"{side}_leg.rx", f"{side}_leg.rx + if(var.fly, 0.6981317, var.sit, 1.5707964, 0) + if(var.stand, {LEG_SWING.format(phase)}, 0)"),
          (f"{side}_leg.rz", f"if(var.party, {z}, {side}_leg.rz)"),
          (f"{side}_leg.ty", "if(var.sit, 1.9, var.party, 0, var.bob)")]
write("parrot", "Vanilla ParrotModel.prepare and setupAnim.", e)

# Bee: wings buzz and legs tuck in flight; a calm flying bee bobs; it rolls
# over (rotLerpRad toward 3.0915928) as it does; a stung bee loses its stinger.
write("bee", "Vanilla BeeModel.setupAnim.", [
    ("var.fly", "if(rig_on_ground, 0, 1)"),
    ("var.bobbing", "if(rig_angry, 0, var.fly)"),
    ("var.wing", "cos(age * 120.32113 * (pi / 180)) * pi * 0.15"),
    ("var.s", "cos(age * 0.18)"),
    ("left_wing.rx", "if(var.fly, right_wing.rx, left_wing.rx)"),
    ("right_wing.ry", "if(var.fly, 0, right_wing.ry)"), ("right_wing.rz", "if(var.fly, var.wing, right_wing.rz)"),
    ("left_wing.ry", "if(var.fly, 0, left_wing.ry)"), ("left_wing.rz", "if(var.fly, -var.wing, left_wing.rz)"),
    ("front_legs.rx", "if(var.bobbing, -var.s * pi * 0.1 + 0.3926991, var.fly, 0.7853982, front_legs.rx)"),
    ("middle_legs.rx", "if(var.fly, 0.7853982, middle_legs.rx)"),
    ("back_legs.rx", "if(var.bobbing, -var.s * pi * 0.05 + 0.7853982, var.fly, 0.7853982, back_legs.rx)"),
    ("left_antenna.rx", "if(var.bobbing, var.s * pi * 0.03, left_antenna.rx)"),
    ("right_antenna.rx", "if(var.bobbing, var.s * pi * 0.03, right_antenna.rx)"),
    ("var.bone", "if(var.bobbing, 0.1 + var.s * pi * 0.025, bone.rx)"),
    ("bone.rx", "if(rig_roll > 0, var.bone + rig_roll * wraprad(3.0915928 - var.bone), var.bone)"),
    ("bone.ty", "if(var.bobbing, 0 - var.s * 0.9, 0)"),
    ("stinger.sx", "if(rig_stinger, 1, 0)"), ("stinger.sy", "if(rig_stinger, 1, 0)"), ("stinger.sz", "if(rig_stinger, 1, 0)"),
])

# Turtle: the quadruped look and walk; on land the flippers paddle sideways
# (faster laying an egg), in water they stroke; one carrying an egg sits a
# pixel lower with its egg belly shown.
on = "rig_on_land"
e = [("var.lay", "if(rig_laying_egg, 4, 1)"), ("var.amp", "if(rig_laying_egg, 2, 1)"),
     ("var.sp", "limb_swing * 5"), ("var.front", "cos(var.lay * var.sp)"), ("var.hind", "cos(var.sp)"),
     ("var.sw", "cos(limb_swing * 0.6662 * 0.6) * (0.5 * limb_speed)"),
     ("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)"),
     ("right_hind_leg.rx", f"if({on}, {LEG.format('')}, var.sw)"),
     ("left_hind_leg.rx", f"if({on}, {LEG.format(' + pi')}, -var.sw)"),
     ("right_front_leg.rx", LEG.format(" + pi")), ("left_front_leg.rx", LEG.format("")),
     ("right_front_leg.ry", f"if({on}, -var.front * 8 * limb_speed * var.amp, right_front_leg.ry)"),
     ("left_front_leg.ry", f"if({on}, var.front * 8 * limb_speed * var.amp, left_front_leg.ry)"),
     ("right_hind_leg.ry", f"if({on}, -var.hind * 3 * limb_speed, right_hind_leg.ry)"),
     ("left_hind_leg.ry", f"if({on}, var.hind * 3 * limb_speed, left_hind_leg.ry)"),
     ("right_front_leg.rz", f"if({on}, right_front_leg.rz, -var.sw)"),
     ("left_front_leg.rz", f"if({on}, left_front_leg.rz, var.sw)")]
for p in ["head", "body", "egg_belly", "right_hind_leg", "left_hind_leg", "right_front_leg", "left_front_leg"]:
    e.append((f"{p}.ty", "if(rig_has_egg, -1, 0)"))
e += [(f"egg_belly.s{a}", "if(rig_has_egg, 1, 0)") for a in "xyz"]
write("turtle", "Vanilla TurtleModel.setupAnim over QuadrupedModel's.", e)

# Armor stand: each limb takes its pose (degrees) from the entity; the sticks
# follow the body. The stand's own mesh also turns its base plate back to
# face south and hides arms and plate as set; its armour has neither.
LIMBS = ["head", "body", "left_arm", "right_arm", "left_leg", "right_leg"]
e = []
for limb in LIMBS:
    e += [(f"{limb}.r{a}", f"torad(rig_pose_{limb}_{a})") for a in "xyz"]
for stick in ["right_body_stick", "left_body_stick", "shoulder_stick"]:
    e += [(f"{stick}.r{a}", f"torad(rig_pose_body_{a})") for a in "xyz"]
write("armor_stand_armor", "Vanilla ArmorStandArmorModel.setupAnim.", e)
write("armor_stand", "Vanilla ArmorStandModel.setupAnim.", e + [
    ("base_plate.ry", "torad(-rig_stand_yaw)"),
    ("base_plate.visible", "rig_show_base_plate"),
    ("left_arm.visible", "rig_show_arms"), ("right_arm.visible", "rig_show_arms"),
])

class Seq:
    """Ordered rig lines where a value is assigned more than once: each
    assignment gets a fresh `var.` name, `cur(name)` reads the latest."""
    def __init__(self):
        self.e, self.n, self.cur_ = [], {}, {}
    def set(self, name, expr):
        k = self.n.get(name, 0) + 1
        self.n[name] = k
        key = f"var.{name}{k}"
        self.e.append((key, expr))
        self.cur_[name] = key
        return key
    def cur(self, name):
        return self.cur_[name]
    def add(self, name, expr):
        return self.set(name, f"{self.cur(name)} + ({expr})")
    def when(self, cond, name, expr):
        """`name = expr` only when `cond`."""
        return self.set(name, f"if({cond}, {expr}, {self.cur(name)})")
    def when_add(self, cond, name, expr):
        return self.when(cond, name, f"{self.cur(name)} + ({expr})")

# Wolf: sitting, begging tilt, the wet shake ripple, tail wag (stopped when
# angry); the baby's model has no real_head/real_tail and sits lower.
def roll(off):
    p = f"clamp((rig_wet_shake + {off}) / 1.8, 0, 1)"
    return f"sin({p} * pi) * sin({p} * pi * 11) * 0.15 * pi"
SIT, BABY, AGE = "is_sitting", "is_child", "if(is_child, 0.5, 1)"
walk = lambda ph: f"cos(limb_swing * 0.6662 + {ph}) * 1.4 * limb_speed"
write("wolf", "Vanilla WolfModel.setupAnim and its adult/baby setSittingPose.", [
    ("var.headz", f"rig_head_roll + {roll(0)}"),
    ("var.age", AGE),
    ("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)"),
    ("head.rz", f"if({BABY}, var.headz, 0)"),
    ("real_head.rx", "0"), ("real_head.ry", "0"), ("real_head.rz", "var.headz"),
    ("body.rx", f"if({SIT}, if({BABY}, 0.7853982 - 1.5707964, 0.7853982), if({BABY}, 0, 1.5707964))"),
    ("body.ry", "0"), ("body.rz", roll(-0.16)),
    ("body.ty", f"if({SIT}, 4 * var.age, 0)"), ("body.tz", f"if({SIT}, -2 * var.age, 0)"),
    ("upper_body.rx", f"if({SIT}, 1.2566371, 1.5707964)"), ("upper_body.ry", "0"),
    ("upper_body.rz", roll(-0.08)), ("upper_body.ty", f"if({SIT}, 2, 0)"),
    ("tail.rx", "rig_tail_angle"), ("tail.ry", f"if(rig_wolf_angry, 0, {walk(0)})"),
    ("tail.rz", f"if({BABY}, {roll(-0.2)}, 0)"),
    ("tail.ty", f"if({SIT}, 9 * var.age, 0)"), ("tail.tz", f"if({SIT}, -2 * var.age, 0)"),
    ("real_tail.rx", "0"), ("real_tail.ry", "0"), ("real_tail.rz", roll(-0.2)),
] + [kv for leg, ph in (("right_hind_leg", "0"), ("left_hind_leg", "pi")) for kv in [
    (f"{leg}.rx", f"if({SIT}, 4.712389, {walk(ph)})"), (f"{leg}.ry", "0"), (f"{leg}.rz", "0"),
    (f"{leg}.ty", f"if({SIT}, 6.7 * var.age, 0)"), (f"{leg}.tz", f"if({SIT}, -5 * var.age, 0)")]]
  + [kv for leg, ph, dx in (("right_front_leg", "pi", "0.01"), ("left_front_leg", "0", "-0.01")) for kv in [
    (f"{leg}.rx", f"if({SIT}, 5.811947, {walk(ph)})"), (f"{leg}.ry", "0"), (f"{leg}.rz", "0"),
    (f"{leg}.tx", f"if({SIT}, {dx} * var.age, 0)"), (f"{leg}.ty", f"if({SIT}, var.age, 0)")]])

# Feline (cat, ocelot): crouch and sprint carry the tail, then walking,
# sitting (adult and baby differ), lying down and the relaxed head.
q = Seq()
C, S, T, B, A = "is_sneaking", "is_sprinting", "is_sitting", "is_child", "var.age"
q.e.append(("var.age", AGE))
LEGS = ["lhl", "rhl", "lfl", "rfl"]
for v in ["hx", "hy", "hz", "htx", "hty", "htz", "btx", "bty", "btz", "t1y", "t1z", "t1tx", "t1ty", "t1tz",
          "t2tx", "t2ty", "t2tz", "t2x"] + [f"{l}{a}" for l in LEGS for a in "xyz"] + [f"{l}t{a}" for l in LEGS for a in "xyz"]:
    q.set(v, "0")
q.set("hx", "torad(head_pitch)"); q.set("hy", "torad(head_yaw)")
q.set("bx", f"if({B}, 0, 1.5707964)")
q.set("t1x", f"if({B}, -0.567232, 0.9)")
# Crouching, else sprinting.
for v, e in [("bty", A), ("hty", f"2 * {A}"), ("t1ty", A), ("t2ty", f"-4 * {A}")]:
    q.when_add(C, v, e)
q.when(f"!{C} && {S}", "t2ty", f"(if({B}, 19.107, 15) + {q.cur('t1ty')}) - if({B}, 0, 20)")
q.when_add(f"{C} || {S}", "t2tz", f"2 * {A}")
q.when(f"{C} || {S}", "t1x", "1.5707964"); q.when(f"{C} || {S}", "t2x", "1.5707964")
# Walking.
W = f"!{T}"
pos = "limb_swing * 0.6662"
for l, run, step in [("lhl", "0", "0"), ("rhl", "0.3", "pi"), ("lfl", "pi + 0.3", "pi"), ("rfl", "pi", "0")]:
    q.when(W, f"{l}x", f"cos({pos} + if({S}, {run}, {step})) * limb_speed")
q.when(W, "t2x", f"1.7278761 + if({S}, 0.31415927, if({C}, 0.47123894, 0.7853982)) * cos(limb_swing) * limb_speed")
# Sitting baby.
SB = f"{T} && {B}"
for v, e in [("bx", "-0.43633232"), ("bty", "1.25"), ("htz", "0.75"), ("t1x", "0.5454154"), ("t1ty", "4"),
             ("t1tz", "-0.9"), ("lhltz", "-0.9"), ("rhltz", "-0.9")]:
    q.when_add(SB, v, e)
# Sitting adult.
SA = f"{T} && !{B}"
q.when(SA, "bx", "0.7853982")
for v, e in [("bty", -4), ("btz", 5), ("hty", -3.3), ("htz", 1), ("t1ty", 8), ("t1tz", -2), ("t2ty", 2), ("t2tz", -0.8),
             ("lflty", 2), ("lfltz", -2), ("rflty", 2), ("rfltz", -2), ("lhlty", 3), ("lhltz", -4), ("rhlty", 3), ("rhltz", -4)]:
    q.when_add(SA, v, f"{e} * {A}")
for v, e in [("t1x", "1.7278761"), ("t2x", "2.670354"), ("lflx", "-0.15707964"), ("rflx", "-0.15707964"),
             ("lhlx", "-1.5707964"), ("rhlx", "-1.5707964")]:
    q.when(SA, v, e)
# Lying down.
LB, LA, a_, at = "rig_lie_down > 0 && is_child", "rig_lie_down > 0 && !is_child", "rig_lie_down", "rig_lie_down_tail"
q.when_add(LB, "btx", "1")
q.when(LB, "hx", f"lerp({a_}, {q.cur('hx')}, 0.17453292)")
q.when(LB, "hz", f"lerp({a_}, {q.cur('hz')}, -1.3089969)")
for v, e in [("htx", 1.5), ("hty", 0.75), ("htz", -0.5), ("rfltx", 3.5), ("rflty", -0.5), ("lfltx", 1.5), ("lflty", -1),
             ("lfltz", -2), ("rhltx", 2.5), ("rhlty", -0.25), ("rhltz", 0.5), ("lhltx", 1.5), ("lhltz", -1),
             ("t1tx", 1), ("t1ty", 0.5), ("t1tz", -0.25)]:
    q.when_add(LB, v, str(e))
for v, e in [("rflx", "-0.7853982"), ("lflx", "-1.5707964"), ("rhlx", "0.6981317"), ("rhly", "0.34906584"),
             ("rhlz", "-0.34906584")]:
    q.when(LB, v, e)
# Vanilla adds the rotLerp result onto the tail (double-applies).
for ax, to in [("x", "-0.5235988"), ("y", "0"), ("z", "-0.17453292")]:
    q.when_add(LB, f"t1{ax}", f"lerp({at}, {q.cur('t1' + ax)}, {to})")
q.when(LA, "hz", f"lerp({a_}, {q.cur('hz')}, -1.2707963)")
q.when(LA, "hy", f"lerp({a_}, {q.cur('hy')}, 1.2707963)")
for v, e in [("lflx", "-1.2707963"), ("rflx", "-0.47079635"), ("rflz", "-0.2"), ("lhlx", "-0.4"), ("rhlx", "0.5"),
             ("rhlz", "-0.5")]:
    q.when(LA, v, e)
for v, e in [("rfltx", A), ("rhltx", f"0.8 * {A}"), ("rhlty", f"2 * {A}")]:
    q.when_add(LA, v, e)
q.when(LA, "t1x", f"lerp({at}, {q.cur('t1x')}, 0.8)")
q.when(LA, "t2x", f"lerp({at}, {q.cur('t2x')}, -0.4)")
q.when("rig_relax > 0", "hx", f"lerp(rig_relax, {q.cur('hx')}, -0.58177644)")
out = list(q.e)
def part(name, rot, tr):
    for ax, r in zip("xyz", rot):
        out.append((f"{name}.r{ax}", r))
    for ax, t in zip("xyz", tr):
        out.append((f"{name}.t{ax}", t))
c = q.cur
part("head", [c("hx"), c("hy"), c("hz")], [c("htx"), c("hty"), c("htz")])
part("body", [c("bx"), "0", "0"], [c("btx"), c("bty"), c("btz")])
part("tail1", [c("t1x"), c("t1y"), c("t1z")], [c("t1tx"), c("t1ty"), c("t1tz")])
part("tail2", [c("t2x"), "0", "0"], [c("t2tx"), c("t2ty"), c("t2tz")])
for l, name in [("lhl", "left_hind_leg"), ("rhl", "right_hind_leg"), ("lfl", "left_front_leg"), ("rfl", "right_front_leg")]:
    part(name, [c(f"{l}{a}") for a in "xyz"], [c(f"{l}t{a}") for a in "xyz"])
write("feline", "Vanilla AdultFelineModel and BabyFelineModel.setupAnim (cat, ocelot).", out)

# Strider: the body follows the head (not while ridden) and rolls; legs
# swing and bob; bristles stream. Speed capped at a quarter.
SP = "min(limb_speed, 0.25)"
e = [("var.sp", SP), ("var.p", "limb_swing"), ("var.flow", "mth_cos(var.p * 1.5 + pi) * var.sp")]
e += [("body.rx", "if(is_ridden, 0, torad(head_pitch))"), ("body.ry", "if(is_ridden, 0, torad(head_yaw))"),
      ("body.rz", "0.1 * mth_sin(var.p * 1.5) * 4 * var.sp"),
      ("body.ty", "if(is_child, 0.5, 1) - if(is_child, 1, 2) * mth_cos(var.p * 1.5) * 2 * var.sp")]
# The legs swing and bob in opposite phases.
for leg, swing, bob in [("left_leg", "", " + pi"), ("right_leg", " + pi", "")]:
    e += [(f"{leg}.rx", f"mth_sin(var.p * 0.75{swing}) * 2 * var.sp"), (f"{leg}.ry", "0"),
          (f"{leg}.rz", f"0.17453292 * mth_cos(var.p * 0.75{swing}) * var.sp"),
          (f"{leg}.ty", f"2 * mth_sin(var.p * 0.75{bob}) * 2 * var.sp")]
adds = ["var.flow * 0.6 + 0.1 * mth_sin(age * 0.4)", "var.flow * 1.2 + 0.1 * mth_sin(age * 0.2)",
        "var.flow * 1.3 + 0.05 * mth_sin(age * -0.4)"]
for names, ax in [(["bristle2", "bristle1", "bristle0"], "rx"),
                  (["right_top_bristle", "right_middle_bristle", "right_bottom_bristle"], "rz"),
                  (["left_top_bristle", "left_middle_bristle", "left_bottom_bristle"], "rz")]:
    e += [(f"{n}.{ax}", f"{n}.{ax} + {a}") for n, a in zip(names, adds)]
write("strider", "Vanilla StriderModel.setupAnim with the adult's and baby's customAnimations.", e)

# End crystal: the glass bobs; the layers spin about an axis tilted pi/3
# round (1, 0, 1)/sqrt2, outer as Ry(spin) * tilt, inner and cube as
# tilt * Ry(spin), each as the ZYX angles vanilla's rotateBy gives.
k = 0.6123724  # sin(pi/3) / sqrt(2)
def zyx(m):  # m: row expressions; R = Rz Ry Rx
    return [f"atan2({m[2][1]}, {m[2][2]})", f"asin(clamp(-({m[2][0]}), -1, 1))", f"atan2({m[1][0]}, {m[0][0]})"]
c, s = "var.c", "var.s"
outer = [[f"0.75 * {c} + 0.25 * {s}", f"-{k} * {c} + {k} * {s}", f"0.25 * {c} + 0.75 * {s}"],
         [f"{k}", "0.5", f"-{k}"],
         [f"0.25 * {c} - 0.75 * {s}", f"{k} * {s} + {k} * {c}", f"0.75 * {c} - 0.25 * {s}"]]
inner = [[f"0.75 * {c} - 0.25 * {s}", f"-{k}", f"0.75 * {s} + 0.25 * {c}"],
         [f"{k} * {c} + {k} * {s}", "0.5", f"{k} * {s} - {k} * {c}"],
         [f"0.25 * {c} - 0.75 * {s}", f"{k}", f"0.25 * {s} + 0.75 * {c}"]]
e = [("var.spin", "torad(age * 3)"), ("var.c", "cos(var.spin)"), ("var.s", "sin(var.spin)"),
     ("var.bob", "mth_sin(age * 0.2) / 2 + 0.5")]
for name, m in [("outer_glass", outer), ("inner_glass", inner), ("cube", inner)]:
    e += [(f"{name}.r{ax}", ex) for ax, ex in zip("xyz", zyx(m))]
e += [("outer_glass.ty", "((var.bob * var.bob + var.bob) * 0.4 - 1.4) * 16 / 2")]
e += [(f"base.s{ax}", "if(rig_shows_bottom, 1, 0)") for ax in "xyz"]
write("end_crystal", "Vanilla EndCrystalModel.setupAnim.", e)

# Guardian: the head looks; the spikes shimmer and pull in (moved from
# where they rest, the same formula at age 0); the eye drops and slides
# toward what it watches; the tail swims.
SPIKE = [(0, -8, 8), (0, -8, -8), (8, -8, 0), (-8, -8, 0), (-8, 0, -8), (8, 0, -8), (8, 0, 8), (-8, 0, 8),
         (0, 8, 8), (0, 8, -8), (8, 8, 0), (-8, 8, 0)]
e = [("head.rx", "torad(head_pitch)"), ("head.ry", "torad(head_yaw)"), ("head.rz", "0"),
     ("var.pull", "(1 - rig_spikes) * 0.55")]
for i, xyz in enumerate(SPIKE):
    e.append((f"var.d{i}", f"(mth_cos(age * 1.5 + {i}) - mth_cos({i})) * 0.01 - var.pull"))
    e += [(f"spike{i}.t{ax}", f"{v} * var.d{i}") for ax, v in zip("xyz", xyz)]
e += [("eye.tx", "if(rig_looking, sqrt(abs(rig_eye_side)) * 2 * signum(rig_eye_side), 0)"),
      ("eye.ty", "if(rig_looking, if(rig_eye_up, 0, 1), 0)"),
      ("var.swim", "mth_sin(rig_guardian_tail) * pi")]
e += [(f"tail{i}.ry", f"var.swim * {a}") for i, a in enumerate(["0.05", "0.1", "0.15"])]
write("guardian", "Vanilla GuardianModel.setupAnim.", e)

# Shared by the armed mobs: per-arm values kept in a Seq as ra*/la* (rotation)
# and rat*/lat* (offset from rest).
def arm_when(q, cond, right_is_target, ax, expr_fn):
    """For the arm `right_is_target` picks (an expression), set its rotation
    axis `ax` to expr_fn(current) when `cond`."""
    q.when(f"({cond}) && ({right_is_target})", f"ra{ax}", expr_fn(q.cur(f"ra{ax}")))
    q.when(f"({cond}) && !({right_is_target})", f"la{ax}", expr_fn(q.cur(f"la{ax}")))

def bob_arms(q, cond="1"):
    q.when_add(cond, "rax", "1 * sin(age * 0.067) * 0.05")
    q.when_add(cond, "raz", "1 * (cos(age * 0.09) * 0.05 + 0.05)")
    q.when_add(cond, "lax", "-1 * sin(age * 0.067) * 0.05")
    q.when_add(cond, "laz", "-1 * (cos(age * 0.09) * 0.05 + 0.05)")

def zombie_arms(q, cond, aggressive, raise_arms, swing):
    q.set("zdrop", f"if({raise_arms}, -pi / if({aggressive}, 1.5, 2.25), 0)")
    q.set("zay", f"if({raise_arms}, 1, -1) * mth_sin({swing} * pi)")
    q.set("zax", f"mth_sin((1 - (1 - {swing}) * (1 - {swing})) * pi)")
    xr = f"{q.cur('zdrop')} + {q.cur('zay')} * 1.2 - {q.cur('zax')} * 0.4"
    yr = f"(0.1 - {q.cur('zay')} * 0.6)"
    side = f"if({raise_arms}, 1, -1)"
    for v, e in [("rax", xr), ("ray", f"-{side} * {yr}"), ("raz", "0"), ("lax", xr), ("lay", f"{side} * {yr}"), ("laz", "0")]:
        q.when(cond, v, e)

def swing_weapon_down(q, cond, main_right, swing):
    q.set("wa2", f"mth_sin({swing} * pi)")
    q.set("wa", f"mth_sin((1 - (1 - {swing}) * (1 - {swing})) * pi)")
    for v, e in [("raz", "0"), ("laz", "0"), ("ray", "0.15707964"), ("lay", "-0.15707964")]:
        q.when(cond, v, e)
    main = f"-1.8849558 + mth_cos(age * 0.09) * 0.15 + ({q.cur('wa2')} * 2.2 - {q.cur('wa')} * 0.4)"
    off = f"-0.0 + mth_cos(age * 0.19) * 0.5 + ({q.cur('wa2')} * 1.2 - {q.cur('wa')} * 0.4)"
    q.when(f"({cond}) && ({main_right})", "rax", main); q.when(f"({cond}) && ({main_right})", "lax", off)
    q.when(f"({cond}) && !({main_right})", "lax", main); q.when(f"({cond}) && !({main_right})", "rax", off)
    bob_arms(q, cond)

def crossbow_hold(q, cond, right, hx, hy):
    sign = f"if({right}, 1, -1)"
    arm_when(q, cond, right, "y", lambda _: f"-0.3 * {sign} + {hy}")
    arm_when(q, cond, right, "x", lambda _: f"-1.5707964 + {hx} + 0.1")
    arm_when(q, cond, f"!({right})", "y", lambda _: f"0.6 * {sign} + {hy}")
    arm_when(q, cond, f"!({right})", "x", lambda _: f"-1.5 + {hx}")

def crossbow_charge(q, cond, right):
    sign = f"if({right}, 1, -1)"
    t = "(clamp(rig_ticks_using, 0, 25) / 25)"
    arm_when(q, cond, right, "y", lambda _: f"-0.8 * {sign}")
    arm_when(q, cond, right, "x", lambda _: "-0.97079635")
    arm_when(q, cond, f"!({right})", "y", lambda _: f"lerp({t}, 0.4, 0.85) * {sign}")
    arm_when(q, cond, f"!({right})", "x", lambda _: f"lerp({t}, -0.97079635, -1.5707964)")

def emit_arms(q, out, extra=()):
    for side, part in (("r", "right_arm"), ("l", "left_arm")):
        out += [(f"{part}.r{a}", q.cur(f"{side}a{a}")) for a in "xyz"]
    for v, part, ax in extra:
        out.append((f"{part}.t{ax}", q.cur(v)))

# Illager (pillager, vindicator, evoker, illusioner): walk or ride, then the
# arm pose; crossed arms swap for the free ones.
q = Seq()
P = "rig_illager_pose"
q.set("hx", "torad(head_pitch)"); q.set("hy", "torad(head_yaw)")
RIDE = "is_riding"
walk_r, walk_l = "mth_cos(limb_swing * 0.6662 + pi) * 2 * limb_speed * 0.5", "mth_cos(limb_swing * 0.6662) * 2 * limb_speed * 0.5"
q.set("rax", f"if({RIDE}, -0.62831855, {walk_r})"); q.set("ray", "0"); q.set("raz", "0")
q.set("lax", f"if({RIDE}, -0.62831855, {walk_l})"); q.set("lay", "0"); q.set("laz", "0")
zombie_arms(q, f"{P} == 1 && !rig_has_item", "1", "1", "rig_swing")
bob_arms(q, f"{P} == 1 && !rig_has_item")
swing_weapon_down(q, f"{P} == 1 && rig_has_item", "!rig_left_handed", "rig_swing")
for v, e in [("rax", "mth_cos(age * 0.6662) * 0.25"), ("ray", "0"), ("raz", "2.3561945"),
             ("lax", "mth_cos(age * 0.6662) * 0.25"), ("lay", "0"), ("laz", "-2.3561945")]:
    q.when(f"{P} == 2", v, e)
hx, hy = q.cur("hx"), q.cur("hy")
for v, e in [("ray", f"-0.1 + {hy}"), ("rax", f"-1.5707964 + {hx}"), ("lax", f"-0.9424779 + {hx}"),
             ("lay", f"{hy} - 0.4"), ("laz", "1.5707964")]:
    q.when(f"{P} == 3", v, e)
crossbow_hold(q, f"{P} == 4", "1", hx, hy)
crossbow_charge(q, f"{P} == 5", "1")
for v, e in [("rax", "mth_cos(age * 0.6662) * 0.05"), ("ray", "0"), ("raz", "2.670354"),
             ("lax", "mth_cos(age * 0.6662) * 0.05"), ("lay", "0"), ("laz", "-2.3561945")]:
    q.when(f"{P} == 6", v, e)
out = list(q.e)
out += [("head.rx", hx), ("head.ry", hy), ("head.rz", "0")]
emit_arms(q, out)
out += [("right_leg.rx", f"if({RIDE}, -1.4137167, mth_cos(limb_swing * 0.6662) * 1.4 * limb_speed * 0.5)"),
        ("right_leg.ry", f"if({RIDE}, 0.31415927, 0)"), ("right_leg.rz", f"if({RIDE}, 0.07853982, 0)"),
        ("left_leg.rx", f"if({RIDE}, -1.4137167, mth_cos(limb_swing * 0.6662 + pi) * 1.4 * limb_speed * 0.5)"),
        ("left_leg.ry", f"if({RIDE}, -0.31415927, 0)"), ("left_leg.rz", f"if({RIDE}, -0.07853982, 0)")]
out += [(f"arms.s{a}", f"if({P} == 0, 1, 0)") for a in "xyz"]
out += [(f"{arm}.s{a}", f"if({P} == 0, 0, 1)") for arm in ("right_arm", "left_arm") for a in "xyz"]
write("illager", "Vanilla IllagerModel.setupAnim.", out)

# Piglin, piglin brute, zombified piglin.
q = Seq()
P, Z, SW, MR = "rig_piglin_pose", "rig_zombified", "rig_swing", "!rig_left_handed"
q.set("hx", "if(rig_fall_flying, -0.7853982, torad(head_pitch))"); q.set("hy", "torad(head_yaw)")
q.set("hz", "head.rz")
q.set("bx", "body.rx"); q.set("by", "body.ry")
for v in ["htx", "hty", "bty", "ratx", "raty", "ratz", "latx", "laty", "latz", "rltz", "lltz"]:
    q.set(v, "0")
sv = "rig_speed_value"
q.set("rax", f"mth_cos(limb_swing * 0.6662 + pi) * 2 * limb_speed * 0.5 / {sv}"); q.set("raz", "right_arm.rz")
q.set("lax", f"mth_cos(limb_swing * 0.6662) * 2 * limb_speed * 0.5 / {sv}"); q.set("laz", "left_arm.rz")
q.when_add("is_riding", "rax", "-0.62831855"); q.when_add("is_riding", "lax", "-0.62831855")
q.set("ray", "0"); q.set("lay", "0")
# The humanoid attack swing (zombified always; a piglin unless it swings a weapon down).
SWD = f"!{Z} && {SW} > 0 && {P} == 0"
HA = f"{SW} > 0 && !({SWD})"
q.set("hb", f"mth_sin(sqrt({SW}) * (pi * 2)) * 0.2 * if({MR}, 1, -1)")
q.when(HA, "by", q.cur("hb"))
by = q.cur("by")
ag = "if(is_child, 0.5, 1)"
restx = "if(is_child, 4, 5)"
q.when(HA, "ratz", f"mth_sin({by}) * 5 * {ag}"); q.when(HA, "ratx", f"-mth_cos({by}) * 5 * {ag} - -{restx}")
q.when(HA, "latz", f"-mth_sin({by}) * 5 * {ag}"); q.when(HA, "latx", f"mth_cos({by}) * 5 * {ag} - {restx}")
q.when_add(HA, "ray", by); q.when_add(HA, "lay", by); q.when_add(HA, "lax", by)
q.set("t1", f"(1 - {SW}) * (1 - {SW})")
q.set("aa", f"mth_sin((1 - {q.cur('t1')} * {q.cur('t1')}) * pi)")
q.set("bb", f"mth_sin({SW} * pi) * -({q.cur('hx')} - 0.7) * 0.75")
arm_when(q, HA, MR, "x", lambda c: f"{c} - ({q.cur('aa')} * 1.2 + {q.cur('bb')})")
arm_when(q, HA, MR, "y", lambda c: f"{c} + {by} * 2")
arm_when(q, HA, MR, "z", lambda c: f"{c} + mth_sin({SW} * pi) * -0.4")
zombie_arms(q, Z, "rig_aggressive", "!is_child || !rig_has_item", SW)
swing_weapon_down(q, SWD, MR, SW)
C = "is_sneaking"
q.when(C, "bx", "0.5"); q.when_add(C, "rax", "0.4"); q.when_add(C, "lax", "0.4")
for v, e in [("rltz", 4), ("lltz", 4), ("hty", 4.2), ("bty", 3.2), ("laty", 3.2), ("raty", 3.2)]:
    q.when_add(C, v, str(e))
bob_arms(q)
q.set("da", "if(is_child, 5, 30) * (pi / 180)")
q.set("fq", "age * 0.1 + limb_swing * 0.5"); q.set("amp", "0.08 + limb_speed * 0.4")
q.set("lez", f"-{q.cur('da')} - mth_cos({q.cur('fq')} * 1.2) * {q.cur('amp')}")
q.set("rez", f"{q.cur('da')} + mth_cos({q.cur('fq')}) * {q.cur('amp')}")
D = f"!{Z} && {P} == 4"
q.set("dp", "age / 60")
dp = q.cur("dp")
q.when(D, "rez", f"0.5235988 + pi / 180 * mth_sin({dp} * 30) * 10")
q.when(D, "lez", f"-0.5235988 - pi / 180 * mth_cos({dp} * 30) * 10")
q.when_add(D, "htx", f"mth_sin({dp} * 10)"); q.when_add(D, "hty", f"mth_sin({dp} * 40) + 0.4")
q.when(D, "raz", f"pi / 180 * (70 + mth_cos({dp} * 40) * 10)"); q.when(D, "laz", f"-{q.cur('raz')}")
q.when_add(D, "raty", f"mth_sin({dp} * 40) * 0.5 - 0.5"); q.when_add(D, "laty", f"mth_sin({dp} * 40) * 0.5 + 0.5")
q.when_add(D, "bty", f"mth_sin({dp} * 40) * 0.35")
arm_when(q, f"!{Z} && {P} == 0 && {SW} == 0", MR, "x", lambda _: "-1.8")
crossbow_hold(q, f"!{Z} && {P} == 1", MR, q.cur("hx"), q.cur("hy"))
crossbow_charge(q, f"!{Z} && {P} == 2", MR)
A = f"!{Z} && {P} == 3"
q.when(A, "hx", "0.5"); q.when(A, "hy", "0")
arm_when(q, A, f"!({MR})", "y", lambda _: f"if({MR}, 0.5, -0.5)")
arm_when(q, A, f"!({MR})", "x", lambda _: "-0.9")
out = list(q.e)
c = q.cur
out += [("head.rx", c("hx")), ("head.ry", c("hy")), ("head.rz", c("hz")), ("head.tx", c("htx")), ("head.ty", c("hty")),
        ("body.rx", c("bx")), ("body.ry", c("by")), ("body.ty", c("bty"))]
emit_arms(q, out, [("ratx", "right_arm", "x"), ("raty", "right_arm", "y"), ("ratz", "right_arm", "z"),
                   ("latx", "left_arm", "x"), ("laty", "left_arm", "y"), ("latz", "left_arm", "z")])
rl = "mth_cos(limb_swing * 0.6662) * 1.4 * limb_speed / rig_speed_value"
ll = "mth_cos(limb_swing * 0.6662 + pi) * 1.4 * limb_speed / rig_speed_value"
out += [("right_leg.rx", f"if(is_riding, -1.4137167, {rl})"), ("right_leg.ry", "if(is_riding, 0.31415927, 0.005)"),
        ("right_leg.rz", "if(is_riding, 0.07853982, 0.005)"), ("right_leg.tz", c("rltz")),
        ("left_leg.rx", f"if(is_riding, -1.4137167, {ll})"), ("left_leg.ry", "if(is_riding, -0.31415927, -0.005)"),
        ("left_leg.rz", "if(is_riding, -0.07853982, -0.005)"), ("left_leg.tz", c("lltz")),
        ("left_ear.rz", c("lez")), ("right_ear.rz", c("rez"))]
write("piglin", "Vanilla PiglinModel / ZombifiedPiglinModel.setupAnim over HumanoidModel's.", out)

# Panda: the quadruped walk, then unhappy shaking, sneezing, sitting (eating,
# scared), lying on its back and rolling.
q = Seq()
q.set("hx", "torad(head_pitch)"); q.set("hy", "torad(head_yaw)"); q.set("hz", "head.rz"); q.set("bx", "body.rx")
for leg, ph in [("rh", "0"), ("lh", "pi"), ("rf", "pi"), ("lf", "0")]:
    q.set(f"{leg}x", f"cos(limb_swing * 0.6662 + {ph}) * 1.4 * limb_speed")
names = {"rh": "right_hind_leg", "lh": "left_hind_leg", "rf": "right_front_leg", "lf": "left_front_leg"}
for leg, name in names.items():
    q.set(f"{leg}z", f"{name}.rz")
for v in ["btz", "htz", "hty", "rftz", "lftz", "rhtz", "lhtz"]:
    q.set(v, "0")
U = "rig_panda_unhappy"
q.when(U, "hy", "0.35 * sin(0.6 * age)"); q.when(U, "hz", "0.35 * sin(0.6 * age)")
q.when(U, "rfx", "-0.75 * sin(0.3 * age)"); q.when(U, "lfx", "0.75 * sin(0.3 * age)")
q.when(f"!{U}", "hz", "0")
T = "rig_sneeze_time"
q.when(f"rig_sneezing && {T} < 15", "hx", f"-0.7853982 * {T} / 14")
q.when(f"rig_sneezing && {T} >= 15 && {T} < 20", "hx", f"-0.7853982 + 0.7853982 * floor(({T} - 15) / 5)")
S, s_ = "rig_sit > 0", "rig_sit"
rl = lambda frm, to: f"{frm} + {s_} * wraprad({to} - {frm})"
SB, SA = f"{S} && is_child", f"{S} && !is_child"
q.when(SB, "bx", rl(q.cur("bx"), "0.17453292"))
for v, rest, to in [("btz", 2.5, -1.5), ("htz", -3, -11.5), ("hty", 19, 17.5), ("rftz", -1.5, -5), ("lftz", -1.5, -5),
                    ("rhtz", 6.5, 3), ("lhtz", 6.5, 3)]:
    q.when(SB, v, f"lerp({s_}, {rest}, {to}) - {rest}")
q.when(SA, "bx", rl(q.cur("bx"), "1.7407963")); q.when(SA, "hx", rl(q.cur("hx"), "1.5707964"))
for v, e in [("rfz", "-0.27079642"), ("lfz", "0.27079642"), ("rhz", "0.5707964"), ("lhz", "-0.5707964")]:
    q.when(S, v, e)
E = f"{S} && rig_eating"
q.when(E, "hx", "1.5707964 + 0.2 * sin(age * 0.6)")
q.when(E, "rfx", "-0.4 - 0.2 * sin(age * 0.6)"); q.when(E, "lfx", "-0.4 - 0.2 * sin(age * 0.6)")
K = f"{S} && rig_scared"
q.when(K, "hx", "2.1707964"); q.when(K, "rfx", "-0.9"); q.when(K, "lfx", "-0.9")
for v in ["rhz", "lhz", "rfz", "lfz"]:
    q.when(f"!({S})", v, "0")
L = "rig_lie_on_back > 0"
for v, e in [("rhx", "-0.6 * sin(age * 0.15)"), ("lhx", "0.6 * sin(age * 0.15)"), ("rfx", "0.3 * sin(age * 0.25)"),
             ("lfx", "-0.3 * sin(age * 0.25)")]:
    q.when(L, v, e)
q.when(L, "hx", f"{q.cur('hx')} + rig_lie_on_back * wraprad(1.5707964 - {q.cur('hx')})")
O = "rig_roll_amount > 0"
q.when(O, "hx", f"{q.cur('hx')} + rig_roll_amount * wraprad(2.0561945 - {q.cur('hx')})")
for v, e in [("rhx", "-0.5 * sin(age * 0.5)"), ("lhx", "0.5 * sin(age * 0.5)"), ("rfx", "0.5 * sin(age * 0.5)"),
             ("lfx", "-0.5 * sin(age * 0.5)")]:
    q.when(O, v, e)
out = list(q.e)
c = q.cur
out += [("head.rx", c("hx")), ("head.ry", c("hy")), ("head.rz", c("hz")), ("head.ty", c("hty")), ("head.tz", c("htz")),
        ("body.rx", c("bx")), ("body.tz", c("btz"))]
for leg, name in names.items():
    out += [(f"{name}.rx", c(f"{leg}x")), (f"{name}.rz", c(f"{leg}z")), (f"{name}.tz", c(f"{leg}tz"))]
write("panda", "Vanilla PandaModel.setupAnim (QuadrupedModel's first), with BabyPandaModel.animateSitting.", out)

# Horses, donkeys, mules (and their babies): head look and graze, rearing,
# the walk, the tail swish. rig_equine_kind picks the model's numbers.
K = "rig_equine_kind"
def by_kind(adult, baby_horse, baby_donkey):
    return f"if({K} == 0, {adult}, if({K} == 1, {baby_horse}, {baby_donkey}))"
st, eat, fd = "rig_stand_anim", "rig_eat", "rig_feeding"
e = [
    ("var.yaw", "torad(clamp(head_yaw, -20, 20))"),
    ("var.pitch", "torad(head_pitch) + if(limb_speed > 0.2, cos(limb_swing * 0.8) * 0.15 * limb_speed, 0)"),
    ("var.ist", f"1 - {st}"),
    ("var.age", "if(rig_equine_kind == 0, 1, 0.5)"),
    ("var.sa", by_kind("0.2617994", "0.2617994", "1.0471976")),
    ("var.ly", by_kind("12", "4", "1")), ("var.lz", by_kind("4", "0", "0.5")),
    ("var.lx", by_kind("-1.0471976", "-1.0471976", "0")), ("var.tx", by_kind("0", "-1.5707964", "-0.7853982")),
    ("var.ep", f"if({K} == 2, torad(-30), var.pitch)"), ("var.eat", f"if({K} == 2, 1.5707964, 2.1816616)"),
    ("var.sin", "sin(age)"), ("var.soe", f"max({st}, {eat})"),
    ("var.base", f"(1 - var.soe) * (0.5235988 + var.ep + {fd} * var.sin * 0.05)"),
    ("head_parts.rx", f"{st} * (0.2617994 + var.ep) + {eat} * (var.eat + var.sin * 0.05) + var.base"),
    ("head_parts.ry", f"var.yaw * ({st} + (1 - var.soe))"), ("head_parts.rz", "0"),
    ("head_parts.ty", by_kind(f"lerp({eat}, lerp({st}, 0, -8), 7)", f"lerp({eat}, lerp({st}, 0, -2), 2)",
                              f"{eat} * (-1.2 - (-3))")),
    ("head_parts.tz", by_kind(f"{st} * (-4 - (-12))", f"{st} * (-4 - (-6))", f"{st} * (-3.6 - (-5))")),
    ("body.rx", f"{st} * -0.7853982"), ("body.ry", "0"), ("body.rz", "0"),
    ("var.la", "cos(limb_swing * 0.6662 + pi)"), ("var.lxr", "var.la * 0.8 * limb_speed"),
    ("var.sla", f"var.sa * {st}"), ("var.bob", "cos(age * 0.6 + pi)"),
    ("left_front_leg.rx", f"(var.lx + var.bob) * {st} + var.lxr * var.ist"),
    ("right_front_leg.rx", f"(var.lx - var.bob) * {st} - var.lxr * var.ist"),
    ("left_hind_leg.rx", "var.sla - var.la * 0.5 * limb_speed * var.ist"),
    ("right_hind_leg.rx", "var.sla + var.la * 0.5 * limb_speed * var.ist"),
]
for leg in ["left_front_leg", "right_front_leg", "left_hind_leg", "right_hind_leg"]:
    e += [(f"{leg}.ry", "0"), (f"{leg}.rz", "0")]
e += [("left_front_leg.ty", f"-var.ly * {st}"), ("left_front_leg.tz", f"var.lz * {st}"),
      ("right_front_leg.ty", f"-var.ly * {st}"),
      ("right_front_leg.tz", f"var.lz * {st} + if({K} == 2, -5.3 - (-5.4), 0)"),
      ("var.hly", f"3.5 + {st} * (-0.3 - 3.5)"),
      ("left_hind_leg.ty", f"if({K} == 2, var.hly - 3.5, 0)"),
      ("right_hind_leg.ty", f"if({K} == 2, (var.hly + {st} * (-0.3 - var.hly)) - 3.5, 0)"),
      ("tail.rx", "var.tx + 0.5235988 + limb_speed * 0.75"),
      ("tail.ry", "if(rig_tail_swish, cos(age * 0.7), 0)"), ("tail.rz", "0"),
      ("tail.ty", "limb_speed * var.age"), ("tail.tz", "limb_speed * 2 * var.age")]
write("equine", "Vanilla AbstractEquineModel.setupAnim with the adult, baby horse and baby donkey hooks.", e)
