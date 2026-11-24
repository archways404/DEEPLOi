import os
import time


print(
    f"compose worker ready; token={os.environ.get('ACCEPTANCE_TOKEN', '')}",
    flush=True,
)
while True:
    time.sleep(30)
