export let count = 0;
export function inc() { count += 1; return count; }
let value = 10;
export { value as default, value as alias };
export function bump() { value += 3; return value; }
