# Differentiable tensors in Rebis

Rebis's numeric plane remains exact. It uses rational and turned quantities to
answer auditable questions and must never silently acquire floating-point
rounding. Training is a separate, explicitly approximate domain built from
small layers.

## Current implementation and planned layers

The crate currently implements the first two layers only:

1. **Tensor value** — dense shape plus `f32` values. No graph and no model.
2. **Backend contract** — allocation, readback, elementwise add/multiply, and
   matrix multiplication. The dependency-free CPU backend defines their
   meaning.

The following are design direction, not APIs available in `kaos-tensor` yet:

3. **Operations** — reductions, broadcasting, and neural operations composed
   from the base where practical.
4. **Gradient tape** — reverse-mode differentiation.
5. **Parameters and optimizer** — named tensors and optimizers.
6. **Model** — embedding, normalization, attention, and feed-forward layers.
7. **Rebis crossing** — explicit host capabilities for bounded data,
   training, evaluation, and checkpoints.
8. **Accelerator** — another backend behind the same contract.

Add each layer only when it has a useful, testable role. Keep an operation as
composition until profiling shows that a dedicated kernel matters.

For example, the current CPU backend can multiply two matrices:

```rust
use kaos_tensor::{Cpu, Shape, Tensor};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let left = Tensor::from_vec(Cpu, Shape::new(vec![2, 2])?, vec![1.0, 2.0, 3.0, 4.0])?;
    let right = Tensor::from_vec(Cpu, Shape::new(vec![2, 2])?, vec![5.0, 6.0, 7.0, 8.0])?;
    let product = left.matmul(&right)?;
    assert_eq!(product.to_vec()?, vec![19.0, 22.0, 43.0, 50.0]);
    Ok(())
}
```

## Boundaries

These are boundaries for any future host integration; the crate does not yet
load corpora, train models, or write checkpoints.

- Exact numeric values cross into tensors only through an explicit approximate
  conversion.
- Tensor data never becomes ordinary prompt text implicitly.
- Loading corpora and writing checkpoints are host capabilities, not powers
  granted by tensor syntax.
- Allocation, steps, elapsed time and checkpoint size are host-bounded.
- The CPU backend remains available for deterministic tests and machines with
  no accelerator.

