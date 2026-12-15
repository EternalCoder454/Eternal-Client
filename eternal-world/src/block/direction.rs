//! The six block faces (vanilla `Direction`).

#[derive(Clone, Debug, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Direction {
    /// Vanilla `Direction.values()`, indexed by the 3D data value.
    pub const VALUES: [Direction; 6] = [
        Direction::Down,
        Direction::Up,
        Direction::North,
        Direction::South,
        Direction::West,
        Direction::East,
    ];

    pub fn opposite(self) -> Self {
        match self {
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
            Direction::North => Direction::South,
            Direction::South => Direction::North,
            Direction::West => Direction::East,
            Direction::East => Direction::West,
        }
    }

    pub fn offset(&self) -> [i32; 3] {
        match self {
            Direction::Down => [0, -1, 0],
            Direction::Up => [0, 1, 0],
            Direction::North => [0, 0, -1],
            Direction::South => [0, 0, 1],
            Direction::West => [-1, 0, 0],
            Direction::East => [1, 0, 0],
        }
    }

    /// Vanilla `Direction.from3DDataValue`: `abs(id % 6)`, Java's remainder.
    pub fn from_3d(id: i32) -> Self {
        Self::VALUES[(id % 6).unsigned_abs() as usize]
    }

    pub fn is_horizontal(self) -> bool {
        self.axis() != 1
    }

    /// Vanilla `Direction.get2DDataValue`; -1 for up and down.
    pub fn data_2d(self) -> i32 {
        match self {
            Direction::South => 0,
            Direction::West => 1,
            Direction::North => 2,
            Direction::East => 3,
            Direction::Down | Direction::Up => -1,
        }
    }

    /// Vanilla `Direction.getCounterClockWise` about Y; up and down stay.
    pub fn counter_clockwise(self) -> Self {
        match self {
            Direction::North => Direction::West,
            Direction::West => Direction::South,
            Direction::South => Direction::East,
            Direction::East => Direction::North,
            vertical => vertical,
        }
    }

    /// The index of the direction's axis: 0 for X, 1 for Y, 2 for Z.
    pub fn axis(self) -> usize {
        match self {
            Direction::West | Direction::East => 0,
            Direction::Down | Direction::Up => 1,
            Direction::North | Direction::South => 2,
        }
    }

    /// The unit step along the direction.
    pub fn step(self) -> glam::DVec3 {
        let [x, y, z] = self.offset();
        glam::dvec3(x.into(), y.into(), z.into())
    }

    /// The block-state property value, vanilla `getSerializedName`.
    pub fn name(self) -> &'static str {
        match self {
            Direction::Down => "down",
            Direction::Up => "up",
            Direction::North => "north",
            Direction::South => "south",
            Direction::West => "west",
            Direction::East => "east",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "down" => Some(Direction::Down),
            "up" => Some(Direction::Up),
            "north" => Some(Direction::North),
            "south" => Some(Direction::South),
            "west" => Some(Direction::West),
            "east" => Some(Direction::East),
            _ => None,
        }
    }

    /// The default table's shade, for the item paths that bake it in; terrain
    /// looks its dimension's table up at mesh time instead.
    pub fn shade_light(&self) -> f32 {
        CardinalLighting::DEFAULT.by_face(*self)
    }

    /// Vanilla `Direction.getApproximateNearest`: the direction whose normal
    /// has the largest positive dot with `v`, in float precision; `North`
    /// when none is positive.
    pub fn approximate_nearest(v: glam::DVec3) -> Self {
        let (x, y, z) = (v.x as f32, v.y as f32, v.z as f32);
        let mut result = Direction::North;
        // Java's `Float.MIN_VALUE`: the smallest subnormal.
        let mut highest = f32::from_bits(1);
        for direction in [
            Direction::Down,
            Direction::Up,
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ] {
            let [nx, ny, nz] = direction.offset();
            let dot = x * nx as f32 + y * ny as f32 + z * nz as f32;
            if dot > highest {
                highest = dot;
                result = direction;
            }
        }
        result
    }
}

/// Vanilla `CardinalLighting`: the per-face brightness a dimension shades
/// block faces with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardinalLighting {
    pub down: f32,
    pub up: f32,
    pub north: f32,
    pub south: f32,
    pub west: f32,
    pub east: f32,
}

impl CardinalLighting {
    pub const DEFAULT: Self = Self {
        down: 0.5,
        up: 1.0,
        north: 0.8,
        south: 0.8,
        west: 0.6,
        east: 0.6,
    };
    pub const NETHER: Self = Self {
        down: 0.9,
        up: 0.9,
        north: 0.8,
        south: 0.8,
        west: 0.6,
        east: 0.6,
    };

    pub fn by_face(&self, dir: Direction) -> f32 {
        match dir {
            Direction::Down => self.down,
            Direction::Up => self.up,
            Direction::North => self.north,
            Direction::South => self.south,
            Direction::West => self.west,
            Direction::East => self.east,
        }
    }
}

impl From<Direction> for pomme_protocol::serverbound::Direction {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Down => Self::Down,
            Direction::Up => Self::Up,
            Direction::North => Self::North,
            Direction::South => Self::South,
            Direction::West => Self::West,
            Direction::East => Self::East,
        }
    }
}
