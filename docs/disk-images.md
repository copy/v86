# Disk images

v86 uses raw disk images; qcow2 and other disk formats must first be converted to raw images.

## Loading split images on static hosts

If a web server does not support HTTP Range requests, or if the image is hosted on a static file host, v86 can load a raw image in fixed-size chunks. Split the image with [`tools/split-image.py`](../tools/split-image.py):

```sh
python3 tools/split-image.py 8M path/to/disk.img images/disk.img-%d-%d
```

This creates files such as `images/disk.img-0-8388608` and `images/disk.img-8388608-16777216`. The second number is the requested end offset; the script pads the final chunk to the full chunk size.

Configure the corresponding drive with the original image size and the same chunk size:

```js
hda: {
    url: "images/disk.img",
    async: true,
    size: 536870912, // original, unpadded image size in bytes
    use_parts: true,
    fixed_chunk_size: 8 * 1024 * 1024,
},
```

With these options, v86 requests chunks by appending `-<start-byte>-<end-byte>` to `url`. The `size` value must be the size of the original image, even though the final stored chunk is padded. Upload all generated chunk files alongside the page.

For servers that support Range requests, `use_parts` can be omitted. In that mode, v86 fetches only the ranges needed during asynchronous loading instead of using pre-split files.
