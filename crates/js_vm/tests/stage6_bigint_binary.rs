use js_vm::{BufferHostHooks, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

#[test]
fn arbitrary_precision_bigint_arithmetic_and_bitwise() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const huge = 123456789012345678901234567890n;
        const doubled = huge + huge;
        const sq = (1n << 64n) * (1n << 64n);
        const negBit = (-5n) & 3n;
        const notPos = ~5n;
        const xorNeg = (-1n) ^ 0xffn;
        const shifted = (-16n) >> 2n;
        const powVal = 2n ** 100n;
        const intN = BigInt.asIntN(8, 200n);
        const uintN = BigInt.asUintN(8, -1n);
        [
            typeof huge,
            doubled.toString(),
            (sq >> 128n).toString(),
            negBit.toString(),
            notPos.toString(),
            xorNeg.toString(),
            shifted.toString(),
            powVal.toString(16),
            intN.toString(),
            uintN.toString(),
            (1n == 1),
            (1n === 1),
            (1n < 1.5),
            (2n > 1.5),
            Boolean(0n),
            Boolean(1n),
        ].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "bigint|246913578024691357802469135780|1|3|-6|-256|-4|10000000000000000000000000|-56|255|true|false|true|true|false|true"
    );

    // Mixing BigInt & Number, unary +, unsigned >>>, and new BigInt() must throw TypeError.
    for bad in [
        "1n + 1",
        "1n - 1",
        "+1n",
        "1n >>> 1n",
        "new BigInt(1)",
        "1n / 0n",
    ] {
        assert!(
            matches!(rt.eval_script(realm, bad, false), Err(VmError::Throw(_))),
            "expected throw for {bad}"
        );
    }
}

#[test]
fn all_11_typed_arrays_and_data_view() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const i8 = new Int8Array([-1, 127]);
        const u8 = new Uint8Array([255, 1]);
        const u8c = new Uint8ClampedArray([-10, 2.5, 3.5, 300]);
        const i16 = new Int16Array([-1000, 1000]);
        const u16 = new Uint16Array([65535]);
        const i32 = new Int32Array([-123456]);
        const u32 = new Uint32Array([4000000000]);
        const f32 = new Float32Array([1.5]);
        const f64 = new Float64Array([3.25]);
        const bi64 = new BigInt64Array([-9007199254740993n]);
        const bu64 = new BigUint64Array([18446744073709551615n]);

        const mapped = u8.map(x => x - 1).join(",");
        const rev = i8.reverse().join(",");

        const buf = new ArrayBuffer(20);
        const dv = new DataView(buf);
        dv.setUint16(0, 0x1234, false);
        dv.setUint16(2, 0x1234, true);
        dv.setFloat64(4, 2.5, false);
        dv.setBigInt64(12, -42n, true);

        let dvOob = false;
        try {
            dv.getUint32(18);
        } catch (e) {
            dvOob = (e instanceof RangeError);
        }

        [
            u8c.join(","),
            i16[0],
            u16[0],
            i32[0],
            u32[0],
            f32[0],
            f64[0],
            bi64[0].toString(),
            bu64[0].toString(),
            BigInt64Array.BYTES_PER_ELEMENT,
            mapped,
            rev,
            dv.getUint8(0).toString(16),
            dv.getUint8(2).toString(16),
            dv.getFloat64(4, false),
            dv.getBigInt64(12, true).toString(),
            dvOob,
        ].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "0,2,4,255|-1000|65535|-123456|4000000000|1.5|3.25|-9007199254740993|18446744073709551615|8|254,0|127,-1|12|34|2.5|-42|true"
    );
}
