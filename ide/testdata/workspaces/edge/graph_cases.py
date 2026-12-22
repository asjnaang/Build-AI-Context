import os
from typing import Generic, TypeVar

T = TypeVar("T")


class Box(Generic[T]):
    def get(self) -> T:
        return self.value

    @property
    def size(self):
        return 1

    async def fetch(self):
        return None

    try:
        def hidden_in_try(self):
            return 0
    except Exception:
        pass

    class Inner:
        def inner_method(self):
            return 2


@staticmethod
def decorated():
    return os.sep


async def top_async():
    return None


if True:
    def hidden_in_if():
        return 3
