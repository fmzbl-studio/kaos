// SPDX-License-Identifier: AGPL-3.0-only
//! Backend-neutral tensors for Rebis training.
//!
//! This crate starts with the smallest useful contract: shapes, buffers, and a
//! few operations. [`Cpu`] is the reference implementation. Accelerators must
//! implement the same [`Backend`] contract, which keeps device details out of
//! the tensor language and gives every kernel a deterministic oracle in tests.
//!
//! This is deliberately separate from Rebis's numeric plane. That plane is
//! exact rational arithmetic; training tensors are approximate floating-point
//! values. Crossing between the two must therefore remain explicit.

use std::error::Error;
use std::fmt;

/// The shape of a dense, row-major tensor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape(Vec<usize>);

impl Shape {
    /// Construct a shape, rejecting dimensions whose product does not fit.
    pub fn new(dims: impl Into<Vec<usize>>) -> Result<Self, TensorError> {
        let dims = dims.into();
        dims.iter().try_fold(1usize, |size, dimension| {
            size.checked_mul(*dimension)
                .ok_or(TensorError::ShapeOverflow)
        })?;
        Ok(Self(dims))
    }

    /// The dimensions, outermost first.
    #[must_use]
    pub fn dims(&self) -> &[usize] {
        &self.0
    }

    /// The number of scalar entries in this shape.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.iter().product()
    }

    /// Whether this shape contains no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A tensor operation that could not be performed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TensorError {
    ShapeOverflow,
    DataLength { expected: usize, found: usize },
    ShapeMismatch { left: Shape, right: Shape },
    MatrixRequired { found: Shape },
    MatrixMismatch { left: Shape, right: Shape },
    Backend(String),
}

impl fmt::Display for TensorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShapeOverflow => write!(formatter, "tensor shape is too large"),
            Self::DataLength { expected, found } => {
                write!(
                    formatter,
                    "shape needs {expected} values, but received {found}"
                )
            }
            Self::ShapeMismatch { left, right } => {
                write!(
                    formatter,
                    "tensor shapes {:?} and {:?} do not match",
                    left.dims(),
                    right.dims()
                )
            }
            Self::MatrixRequired { found } => {
                write!(
                    formatter,
                    "operation needs a matrix, but found shape {:?}",
                    found.dims()
                )
            }
            Self::MatrixMismatch { left, right } => write!(
                formatter,
                "matrix shapes {:?} and {:?} cannot be multiplied",
                left.dims(),
                right.dims()
            ),
            Self::Backend(message) => formatter.write_str(message),
        }
    }
}

impl Error for TensorError {}

/// Storage and kernels supplied by one execution device.
///
/// The contract is intentionally small. New operations should first be
/// expressible by composition; only measured hot operations become kernels.
pub trait Backend: Clone {
    type Buffer: Clone;

    // `from_f32` takes `&self` because the receiver is the *backend*, not a
    // value being converted: it reads "make a buffer from these floats, on
    // this device". The usual `from_*` convention is about constructors, and
    // this is not one.
    #[allow(clippy::wrong_self_convention)]
    fn from_f32(&self, values: &[f32]) -> Result<Self::Buffer, TensorError>;
    fn read_f32(&self, buffer: &Self::Buffer) -> Result<Vec<f32>, TensorError>;
    fn add(&self, left: &Self::Buffer, right: &Self::Buffer) -> Result<Self::Buffer, TensorError>;
    fn multiply(
        &self,
        left: &Self::Buffer,
        right: &Self::Buffer,
    ) -> Result<Self::Buffer, TensorError>;
    fn matmul(
        &self,
        left: &Self::Buffer,
        right: &Self::Buffer,
        rows: usize,
        shared: usize,
        columns: usize,
    ) -> Result<Self::Buffer, TensorError>;
}

/// A dense tensor whose storage and kernels belong to `B`.
#[derive(Clone, Debug)]
pub struct Tensor<B: Backend> {
    backend: B,
    shape: Shape,
    buffer: B::Buffer,
}

impl<B: Backend> Tensor<B> {
    pub fn from_vec(backend: B, shape: Shape, values: Vec<f32>) -> Result<Self, TensorError> {
        if shape.len() != values.len() {
            return Err(TensorError::DataLength {
                expected: shape.len(),
                found: values.len(),
            });
        }
        let buffer = backend.from_f32(&values)?;
        Ok(Self {
            backend,
            shape,
            buffer,
        })
    }

    #[must_use]
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn to_vec(&self) -> Result<Vec<f32>, TensorError> {
        self.backend.read_f32(&self.buffer)
    }

    pub fn add(&self, other: &Self) -> Result<Self, TensorError> {
        self.same_shape(other)?;
        let buffer = self.backend.add(&self.buffer, &other.buffer)?;
        Ok(Self {
            backend: self.backend.clone(),
            shape: self.shape.clone(),
            buffer,
        })
    }

    pub fn multiply(&self, other: &Self) -> Result<Self, TensorError> {
        self.same_shape(other)?;
        let buffer = self.backend.multiply(&self.buffer, &other.buffer)?;
        Ok(Self {
            backend: self.backend.clone(),
            shape: self.shape.clone(),
            buffer,
        })
    }

    pub fn matmul(&self, other: &Self) -> Result<Self, TensorError> {
        let [rows, shared] = *self.shape.dims() else {
            return Err(TensorError::MatrixRequired {
                found: self.shape.clone(),
            });
        };
        let [other_shared, columns] = *other.shape.dims() else {
            return Err(TensorError::MatrixRequired {
                found: other.shape.clone(),
            });
        };
        if shared != other_shared {
            return Err(TensorError::MatrixMismatch {
                left: self.shape.clone(),
                right: other.shape.clone(),
            });
        }
        let buffer = self
            .backend
            .matmul(&self.buffer, &other.buffer, rows, shared, columns)?;
        Ok(Self {
            backend: self.backend.clone(),
            shape: Shape(vec![rows, columns]),
            buffer,
        })
    }

    fn same_shape(&self, other: &Self) -> Result<(), TensorError> {
        if self.shape == other.shape {
            Ok(())
        } else {
            Err(TensorError::ShapeMismatch {
                left: self.shape.clone(),
                right: other.shape.clone(),
            })
        }
    }
}

/// The dependency-free reference backend.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cpu;

impl Backend for Cpu {
    type Buffer = Vec<f32>;

    fn from_f32(&self, values: &[f32]) -> Result<Self::Buffer, TensorError> {
        Ok(values.to_vec())
    }

    fn read_f32(&self, buffer: &Self::Buffer) -> Result<Vec<f32>, TensorError> {
        Ok(buffer.clone())
    }

    fn add(&self, left: &Self::Buffer, right: &Self::Buffer) -> Result<Self::Buffer, TensorError> {
        Ok(left.iter().zip(right).map(|(a, b)| a + b).collect())
    }

    fn multiply(
        &self,
        left: &Self::Buffer,
        right: &Self::Buffer,
    ) -> Result<Self::Buffer, TensorError> {
        Ok(left.iter().zip(right).map(|(a, b)| a * b).collect())
    }

    fn matmul(
        &self,
        left: &Self::Buffer,
        right: &Self::Buffer,
        rows: usize,
        shared: usize,
        columns: usize,
    ) -> Result<Self::Buffer, TensorError> {
        let mut output = vec![0.0; rows * columns];
        for row in 0..rows {
            for column in 0..columns {
                output[row * columns + column] = (0..shared)
                    .map(|inner| left[row * shared + inner] * right[inner * columns + column])
                    .sum();
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::{Cpu, Shape, Tensor, TensorError};

    fn tensor(shape: &[usize], values: &[f32]) -> Tensor<Cpu> {
        Tensor::from_vec(Cpu, Shape::new(shape.to_vec()).unwrap(), values.to_vec()).unwrap()
    }

    #[test]
    fn elementwise_operations_preserve_shape() {
        let left = tensor(&[2, 2], &[1.0, 2.0, 3.0, 4.0]);
        let right = tensor(&[2, 2], &[5.0, 6.0, 7.0, 8.0]);

        assert_eq!(
            left.add(&right).unwrap().to_vec().unwrap(),
            [6.0, 8.0, 10.0, 12.0]
        );
        assert_eq!(
            left.multiply(&right).unwrap().to_vec().unwrap(),
            [5.0, 12.0, 21.0, 32.0]
        );
    }

    #[test]
    fn matrices_multiply() {
        let left = tensor(&[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let right = tensor(&[3, 2], &[7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
        let result = left.matmul(&right).unwrap();

        assert_eq!(result.shape().dims(), &[2, 2]);
        assert_eq!(result.to_vec().unwrap(), [58.0, 64.0, 139.0, 154.0]);
    }

    #[test]
    fn shapes_are_checked_before_a_kernel_runs() {
        let left = tensor(&[2], &[1.0, 2.0]);
        let right = tensor(&[1], &[3.0]);

        assert!(matches!(
            left.add(&right),
            Err(TensorError::ShapeMismatch { .. })
        ));
    }
}
