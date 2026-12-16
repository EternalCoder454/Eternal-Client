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
