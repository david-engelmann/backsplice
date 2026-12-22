"""Arrow PyCapsule lifetime bug reproducer model (bug02)."""


class CapsuleOwner:
    def __init__(self, payload: int) -> None:
        self.payload: int | None = payload
        self.released = False

    def release(self) -> None:
        self.payload = None
        self.released = True


def trigger_uaf() -> bool:
    owner = CapsuleOwner(0x1)
    owner.release()
    return owner.released


if __name__ == "__main__":
    print(f"released_while_borrowed={trigger_uaf()}")
