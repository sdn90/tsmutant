export type Properties = ReadonlyMap<PropertyKey, PropertyDescriptor>;

export function propertiesOf(target: object): Properties {
  return new Map(
    Reflect.ownKeys(target).map((key) => [key, Reflect.getOwnPropertyDescriptor(target, key)!]),
  );
}

export const isSameProperty = (
  left: PropertyDescriptor | undefined,
  right: PropertyDescriptor | undefined,
): boolean =>
  left === right ||
  (left !== undefined &&
    right !== undefined &&
    Object.is(left.value, right.value) &&
    left.get === right.get &&
    left.set === right.set &&
    left.writable === right.writable &&
    left.enumerable === right.enumerable &&
    left.configurable === right.configurable);

export function restoreProperties(target: object, wanted: Properties): readonly string[] {
  const fixed: string[] = [];
  for (const key of Reflect.ownKeys(target)) {
    if (!wanted.has(key) && !Reflect.deleteProperty(target, key)) fixed.push(String(key));
  }
  for (const [key, property] of wanted) {
    const isRestored =
      isSameProperty(Reflect.getOwnPropertyDescriptor(target, key), property) ||
      Reflect.defineProperty(target, key, property);
    if (!isRestored) fixed.push(String(key));
  }
  return fixed;
}
