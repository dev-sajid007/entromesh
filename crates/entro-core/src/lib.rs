#![forbid(unsafe_code)]

use entro_format::{Error, GeometryLayout, Limits, NORMAL, POSITION, UV0};

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub uv0: Option<Vec<[f32; 2]>>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Primitive {
    pub fn bounds(&self) -> Option<Bounds> {
        let &first = self.positions.first()?;
        let mut bounds = Bounds {
            min: first,
            max: first,
        };
        for point in &self.positions[1..] {
            for (axis, &value) in point.iter().enumerate() {
                bounds.min[axis] = bounds.min[axis].min(value);
                bounds.max[axis] = bounds.max[axis].max(value);
            }
        }
        Some(bounds)
    }

    pub fn attribute_mask(&self) -> u32 {
        POSITION
            | if self.normals.is_some() { NORMAL } else { 0 }
            | if self.uv0.is_some() { UV0 } else { 0 }
    }

    pub fn index_type(&self) -> u8 {
        u8::from(self.indices.iter().any(|&index| index > u16::MAX.into()))
    }
}

pub fn validate_float<const N: usize>(value: [f32; N]) -> Result<(), Error> {
    if value.into_iter().all(f32::is_finite) {
        Ok(())
    } else {
        Err(Error::InvalidGeometry("non-finite attribute"))
    }
}

pub fn validate_normal(value: [f32; 3]) -> Result<(), Error> {
    validate_float(value)?;
    let squared: f64 = value.into_iter().map(|v| f64::from(v).powi(2)).sum();
    if (0.98_f64.powi(2)..=1.02_f64.powi(2)).contains(&squared) {
        Ok(())
    } else {
        Err(Error::InvalidGeometry(
            "normal outside unit-length tolerance",
        ))
    }
}

pub fn validate_asset(asset: &Asset, limits: &Limits) -> Result<(), Error> {
    if asset.name.is_empty() || asset.name.len() > 256 {
        return Err(Error::InvalidMetadata("invalid name length".into()));
    }
    if asset.primitives.is_empty() {
        return Err(Error::InvalidReference(
            "asset must have at least one primitive",
        ));
    }
    if asset.primitives.len() >= limits.entries as usize {
        return Err(Error::LimitExceeded("directory entries"));
    }
    for primitive in &asset.primitives {
        let count = primitive.positions.len();
        if primitive.normals.as_ref().is_some_and(|n| n.len() != count)
            || primitive.uv0.as_ref().is_some_and(|uv| uv.len() != count)
        {
            return Err(Error::InvalidGeometry("attribute cardinality mismatch"));
        }
        let vertices = u32::try_from(count).map_err(|_| Error::Overflow("vertices"))?;
        let indices =
            u32::try_from(primitive.indices.len()).map_err(|_| Error::Overflow("indices"))?;
        GeometryLayout::new(
            vertices,
            indices,
            primitive.attribute_mask(),
            primitive.index_type(),
            limits,
        )?;
        for &value in &primitive.positions {
            validate_float(value)?;
        }
        for &value in primitive.normals.iter().flatten() {
            validate_normal(value)?;
        }
        for &value in primitive.uv0.iter().flatten() {
            validate_float(value)?;
        }
        if primitive.indices.iter().any(|&index| index >= vertices) {
            return Err(Error::InvalidGeometry("index out of range"));
        }
    }
    Ok(())
}

pub fn triangle() -> Asset {
    Asset {
        name: "triangle".into(),
        primitives: vec![Primitive {
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            normals: Some(vec![[0., 0., 1.]; 3]),
            uv0: Some(vec![[0., 0.], [1., 0.], [0., 1.]]),
            indices: vec![0, 1, 2],
        }],
    }
}

pub fn multi_primitive() -> Asset {
    let mut asset = triangle();
    asset.name = "multi-primitive".into();
    asset.primitives.push(Primitive {
        positions: vec![[0., 0., 1.], [1., 0., 1.], [0., 1., 1.]],
        normals: None,
        uv0: None,
        indices: vec![0, 1, 2],
    });
    asset
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn triangle_bounds_and_cardinality() {
        let mut asset = triangle();
        assert_eq!(
            asset.primitives[0].bounds(),
            Some(Bounds {
                min: [0.; 3],
                max: [1., 1., 0.]
            })
        );
        asset.primitives[0].uv0 = Some(vec![]);
        assert!(matches!(
            validate_asset(&asset, &Limits::default()),
            Err(Error::InvalidGeometry(_))
        ));
    }
}
