"""Compare F12 captures of a paused replay immediately before and after Alt+C."""
import sys

from PIL import Image, ImageChops, ImageStat


def check(replay_path, chat_path):
    with Image.open(replay_path) as replay_image, Image.open(chat_path) as chat_image:
        replay, chat = replay_image.convert("RGB"), chat_image.convert("RGB")
    assert replay.size == chat.size
    width, height = replay.size
    scale = min(1, width / 808, height / 608)
    panel_left = int((width - 800 * scale) / 2)
    margin = (4, height // 4, panel_left - 4, height * 3 // 4)
    assert margin[2] > margin[0], "capture a window with terrain visible beside the 800px dialog"
    terrain = replay.crop(margin)
    assert max(ImageStat.Stat(terrain).stddev) > 10, "reference must show textured terrain"
    difference = ImageChops.difference(terrain, chat.crop(margin))
    assert max(ImageStat.Stat(difference).mean) < 3, "replay chat lost the displayed battlefield"

    center = (width * 2 // 5, height * 2 // 5, width * 3 // 5, height * 3 // 5)
    overlay = ImageChops.difference(replay.crop(center), chat.crop(center))
    assert max(ImageStat.Stat(overlay).mean) > 10, "capture the open chat panel"


if __name__ == "__main__":
    check(*sys.argv[1:])
