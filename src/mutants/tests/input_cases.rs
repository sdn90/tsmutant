pub const INPUT_VALUES: &[&str] = &[
    "0",
    "-0",
    "1",
    "-1",
    "2.5",
    "NaN",
    "''",
    "'a'",
    "true",
    "false",
    "null",
    "undefined",
    "1n",
    "Symbol.iterator",
    "{}",
    "{ valueOf() { log('read'); return 1 } }",
    "{ valueOf() { throw new Error('no value') } }",
];

pub const INPUT_CASES: &[(&str, &str)] = &[
    (
        "arithmetic",
        "log(x + y); log(x - y); log(x * y); log(x / y); log(x % y)",
    ),
    (
        "arithmetic after a guard",
        "if (typeof x === 'number' && typeof y === 'number') log(1 / (x * y), 1 / (x / y), x % y, x + y, x - y)",
    ),
    (
        "bitwise",
        "try { log(x & y, x | y, x ^ y) } catch (e) { log(e.name) } log(x << y, x >> y, x >>> y)",
    ),
    (
        "ordering",
        "log(x < y); log(x <= y); log(x > y); log(x >= y)",
    ),
    (
        "equality",
        "log(x == y, x != y, x === y, x !== y); log(x == null ? 1 : 2, x != null ? 1 : 2, x === undefined ? 1 : 2, x !== y ? 1 : 2, x == y ? 1 : 2)",
    ),
    (
        "ordering in tests",
        "if (x < y) log('low'); else log('high'); log(x > y ? 'more' : 'less'); while (x >= y) { log('loop'); break }",
    ),
    (
        "logical tests",
        "if (x && y) log('both'); if (x || y) log('one'); if (!x || !y) log('missing'); log(x ? 1 : 2, x === y || x == null ? 3 : 4)",
    ),
    (
        "logical values",
        "log(x && y); log(x || y); log(x ?? y); log(!x && !y)",
    ),
    (
        "tests with effects",
        "if (log(x) && log(y)) log('both'); if (+x) log('number'); if (y) log('free'); if (x.a) log('member')",
    ),
    (
        "evaluated more than once",
        "for (const i of [0, 1, 2]) { if (i !== 1 && x) log(i); log(i % 2 === 0 ? x : y) }",
    ),
    (
        "abandoned evaluation",
        "const f = async () => (await x) < (await new Promise(() => {})); f(); function* g() { if ((yield 1) < x) log('low') } g().next(); log('end')",
    ),
    (
        "dead zone",
        "const f = () => { if (late === x) log('same'); if (late || y) log('any') }; try { f() } catch (e) { log(e.name) } let late = 1; f()",
    ),
];
