export let value = 1;
export default 42;
export { value as "foo-bar" };
export function bump() {
    value += 1;
    return value;
}
