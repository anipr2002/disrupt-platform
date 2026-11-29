//! A point cloud packed as `foxglove.PointCloud` packs one.

/// The numeric type of a field, numbered as `foxglove.PackedElementField` numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumericType {
    /// Unsigned 8-bit integer.
    Uint8,
    /// Signed 8-bit integer.
    Int8,
    /// Unsigned 16-bit integer.
    Uint16,
    /// Signed 16-bit integer.
    Int16,
    /// Unsigned 32-bit integer.
    Uint32,
    /// Signed 32-bit integer.
    Int32,
    /// 32-bit float.
    Float32,
    /// 64-bit float.
    Float64,
}

impl NumericType {
    /// Its number in `foxglove.PackedElementField.NumericType`: `UINT8` is 1, `FLOAT64` 8.
    pub fn number(self) -> u8 {
        match self {
            NumericType::Uint8 => 1,
            NumericType::Int8 => 2,
            NumericType::Uint16 => 3,
            NumericType::Int16 => 4,
            NumericType::Uint32 => 5,
            NumericType::Int32 => 6,
            NumericType::Float32 => 7,
            NumericType::Float64 => 8,
        }
    }

    /// Bytes one value takes.
    pub fn size(self) -> usize {
        match self {
            NumericType::Uint8 | NumericType::Int8 => 1,
            NumericType::Uint16 | NumericType::Int16 => 2,
            NumericType::Uint32 | NumericType::Int32 | NumericType::Float32 => 4,
            NumericType::Float64 => 8,
        }
    }
}

/// One field of every point: where in the point it sits and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The field's name, as Foxglove's app names it: `x`, `red`, `intensity`.
    pub name: String,
    /// Bytes from the start of a point.
    pub offset: u32,
    /// What it holds, little-endian.
    pub numeric_type: NumericType,
}

/// Points packed one after another, each `point_stride` bytes holding its `fields`
/// little-endian: the `point_stride`, `fields` and `data` of a `foxglove.PointCloud`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackedCloud {
    /// Bytes from one point to the next. Zero only for the cloud of an empty payload,
    /// which Foxglove's app gives no fields either.
    pub point_stride: u32,
    /// The fields of every point, in the order they sit in it, with no gaps between them.
    pub fields: Vec<Field>,
    /// The points.
    pub data: Vec<u8>,
}

impl PackedCloud {
    /// How many points it holds.
    pub fn len(&self) -> usize {
        match self.point_stride {
            0 => 0,
            stride => self.data.len() / stride as usize,
        }
    }

    /// Whether it holds no points.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The field with this name, if there is one.
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [NumericType; 8] = [
        NumericType::Uint8,
        NumericType::Int8,
        NumericType::Uint16,
        NumericType::Int16,
        NumericType::Uint32,
        NumericType::Int32,
        NumericType::Float32,
        NumericType::Float64,
    ];

    // foxglove/schemas: PackedElementField.proto, `enum NumericType`.
    #[test]
    fn number_should_follow_foxgloves_packed_element_field() {
        let numbers: Vec<u8> = ALL.iter().map(|t| t.number()).collect();

        assert_eq!(numbers, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn size_should_be_the_bytes_of_each_type() {
        let sizes: Vec<usize> = ALL.iter().map(|t| t.size()).collect();

        assert_eq!(sizes, [1, 1, 2, 2, 4, 4, 4, 8]);
    }

    #[test]
    fn len_should_count_whole_points() {
        let cloud = PackedCloud {
            point_stride: 4,
            fields: Vec::new(),
            data: vec![0; 12],
        };

        assert_eq!(cloud.len(), 3);
        assert!(!cloud.is_empty());
    }

    #[test]
    fn len_should_be_zero_when_the_stride_is_zero() {
        assert_eq!(PackedCloud::default().len(), 0);
        assert!(PackedCloud::default().is_empty());
    }

    #[test]
    fn field_should_find_a_field_by_name() {
        let cloud = PackedCloud {
            point_stride: 2,
            fields: vec![Field {
                name: "ring".into(),
                offset: 0,
                numeric_type: NumericType::Uint16,
            }],
            data: Vec::new(),
        };

        assert_eq!(cloud.field("ring").map(|f| f.offset), Some(0));
        assert_eq!(cloud.field("x"), None);
    }
}
