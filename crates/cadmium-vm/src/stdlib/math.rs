use super::*;

pub struct MathModule;

fn float_to_int(f: f64, what: &str) -> VmResult<Value> {
    if f.is_finite() && f.abs() < 9.2e18 {
        Ok(Value::Int(f as i64))
    } else {
        Err(VmError::rt(format!("{what}: result is not representable as int")))
    }
}

impl StdModule for MathModule {
    fn name(&self) -> &'static str {
        "math"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("math", "Mathematical constants and functions.", |ns| {
            macro_rules! unary {
                ($name:expr, $doc:expr, $f:expr) => {
                    ns.register($name, Arity::Exactly(1), concat!("math.", $name, "(x) -> float"), $doc, |_c, a| {
                        let f: fn(f64) -> f64 = $f;
                        Ok(Value::Float(f(arg_num(a, 0, concat!("math.", $name))?)))
                    });
                };
            }
            unary!("sqrt", "Square root.", f64::sqrt);
            unary!("sin", "Sine (radians).", f64::sin);
            unary!("cos", "Cosine (radians).", f64::cos);
            unary!("tan", "Tangent (radians).", f64::tan);
            unary!("ln", "Natural logarithm.", f64::ln);
            unary!("exp", "e raised to x.", f64::exp);

            ns.register("pi", Arity::Exactly(0), "math.pi() -> float", "The constant pi.", |_c, _a| Ok(Value::Float(std::f64::consts::PI)));
            ns.register("abs", Arity::Exactly(1), "math.abs(x) -> number", "Absolute value (keeps ints as ints).", |_c, a| match &a[0] {
                Value::Int(i) => i.checked_abs().map(Value::Int).ok_or_else(|| VmError::rt("math.abs: integer overflow")),
                Value::Float(f) => Ok(Value::Float(f.abs())),
                other => Err(VmError::rt(format!("math.abs: expected number, got {}", other.type_name()))),
            });
            ns.register("floor", Arity::Exactly(1), "math.floor(x) -> int", "Rounds down.", |_c, a| match &a[0] {
                Value::Int(i) => Ok(Value::Int(*i)),
                _ => float_to_int(arg_num(a, 0, "math.floor")?.floor(), "math.floor"),
            });
            ns.register("ceil", Arity::Exactly(1), "math.ceil(x) -> int", "Rounds up.", |_c, a| match &a[0] {
                Value::Int(i) => Ok(Value::Int(*i)),
                _ => float_to_int(arg_num(a, 0, "math.ceil")?.ceil(), "math.ceil"),
            });
            ns.register("round", Arity::Exactly(1), "math.round(x) -> int", "Rounds to nearest, ties away from zero.", |_c, a| match &a[0] {
                Value::Int(i) => Ok(Value::Int(*i)),
                _ => float_to_int(arg_num(a, 0, "math.round")?.round(), "math.round"),
            });
            ns.register("min", Arity::Exactly(2), "math.min(a, b) -> number", "Smaller of two numbers.", |_c, a| {
                Ok(if crate::ops::compare(&a[0], &a[1], "min")?.is_le() { a[0].clone() } else { a[1].clone() })
            });
            ns.register("max", Arity::Exactly(2), "math.max(a, b) -> number", "Larger of two numbers.", |_c, a| {
                Ok(if crate::ops::compare(&a[0], &a[1], "max")?.is_ge() { a[0].clone() } else { a[1].clone() })
            });
            ns.register("pow", Arity::Exactly(2), "math.pow(base, exp) -> number", "Same as `base ** exp`.", |_c, a| {
                crate::ops::binary(cadmium_ir::Instr::Pow, a[0].clone(), a[1].clone())
            });
        });
    }
}
