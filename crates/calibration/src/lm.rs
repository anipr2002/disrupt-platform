//! Levenberg–Marquardt least squares, with the damping scaled by each parameter's own
//! curvature (Marquardt's form), so a focal length of hundreds of pixels and a
//! distortion term of a tenth are stepped alike.

use nalgebra::{DMatrix, DVector};

/// Where a fit ended.
pub(crate) struct Fit {
    /// The parameters found.
    pub params: DVector<f64>,
    /// The residuals there.
    pub residuals: DVector<f64>,
    /// Jᵀ·J there, for the parameters' uncertainty.
    pub normal: DMatrix<f64>,
}

/// The residuals at a point.
pub(crate) type Residuals<'a> = &'a dyn Fn(&DVector<f64>) -> DVector<f64>;
/// The Jacobian at a point, given the residuals there.
pub(crate) type Jacobian<'a> = &'a dyn Fn(&DVector<f64>, &DVector<f64>) -> DMatrix<f64>;

/// The most steps taken; each is a few milliseconds even for many pictures.
const MOST_STEPS: usize = 200;

/// Finds the parameters, starting at `start`, that make the sum of the squares of
/// `residuals` least. `jacobian` gives d(residuals)/d(params) at a point whose
/// residuals it is also given.
pub(crate) fn minimise(
    start: DVector<f64>,
    residuals: Residuals<'_>,
    jacobian: Jacobian<'_>,
) -> Fit {
    let mut params = start;
    let mut r = residuals(&params);
    let mut cost = r.norm_squared();
    let mut j = jacobian(&params, &r);
    let mut damping = 1e-3;
    for _ in 0..MOST_STEPS {
        let jt = j.transpose();
        let normal = &jt * &j;
        let gradient = &jt * &r;
        if gradient.amax() < 1e-14 {
            break;
        }
        let mut stepped = false;
        while damping < 1e12 {
            let mut damped = normal.clone();
            for k in 0..damped.nrows() {
                damped[(k, k)] += damping * normal[(k, k)].max(1e-12);
            }
            let Some(step) = damped.cholesky().map(|c| c.solve(&(-&gradient))) else {
                damping *= 10.0;
                continue;
            };
            let tried = &params + &step;
            let tried_r = residuals(&tried);
            let tried_cost = tried_r.norm_squared();
            if tried_cost.is_finite() && tried_cost < cost {
                let gained = cost - tried_cost;
                let small = step.norm() <= 1e-12 * (params.norm() + 1e-12);
                params = tried;
                r = tried_r;
                cost = tried_cost;
                damping = (damping / 10.0).max(1e-15);
                stepped = !small && gained > 1e-15 * cost.max(1e-300);
                break;
            }
            damping *= 10.0;
        }
        if !stepped {
            break;
        }
        j = jacobian(&params, &r);
    }
    let normal = j.transpose() * &j;
    Fit {
        params,
        residuals: r,
        normal,
    }
}

/// A column of the Jacobian by central differences: d(`f`)/d(`params[k]`).
pub(crate) fn column(
    f: &dyn Fn(&DVector<f64>) -> DVector<f64>,
    params: &DVector<f64>,
    k: usize,
) -> DVector<f64> {
    let h = 1e-6 * params[k].abs().max(1e-3);
    let mut up = params.clone();
    up[k] += h;
    let mut down = params.clone();
    down[k] -= h;
    (f(&up) - f(&down)) / (2.0 * h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimise_should_find_the_bottom_of_rosenbrocks_valley() {
        // r = (10 (y − x²), 1 − x): least at (1, 1).
        let residuals =
            |p: &DVector<f64>| DVector::from_vec(vec![10.0 * (p[1] - p[0] * p[0]), 1.0 - p[0]]);
        let jacobian = |p: &DVector<f64>, _: &DVector<f64>| {
            DMatrix::from_row_slice(2, 2, &[-20.0 * p[0], 10.0, -1.0, 0.0])
        };
        let fit = minimise(DVector::from_vec(vec![-1.2, 1.0]), &residuals, &jacobian);
        assert!((fit.params[0] - 1.0).abs() < 1e-8 && (fit.params[1] - 1.0).abs() < 1e-8);
    }

    #[test]
    fn column_should_match_a_known_derivative() {
        let f = |p: &DVector<f64>| DVector::from_vec(vec![p[0].sin() * p[1], p[1] * p[1]]);
        let at = DVector::from_vec(vec![0.4, 3.0]);
        let d = column(&f, &at, 0);
        assert!((d[0] - 0.4f64.cos() * 3.0).abs() < 1e-7);
        assert!(d[1].abs() < 1e-9);
    }
}
