type Alias = int


class Pair[T]:
    def first(self) -> T:
        return self.left


def identity[T](value: T) -> T:
    return value
