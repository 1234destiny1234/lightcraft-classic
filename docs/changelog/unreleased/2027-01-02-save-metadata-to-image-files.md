## Library

- **Save into the image file:** with a new Settings choice, Save Metadata to File writes a JPEG original's changed metadata into the file instead of an `.xmp` sidecar, and the filter bar shows photos still waiting to be written. (#2810)
  - Settings ▸ Import ▸ Metadata in image files gains "Write metadata into image files on Save Metadata to File" (off by default). With it on, a JPEG original's changed categories, keywords and people included, go into the file, previewed in the Metadata in Image Files window as Write Metadata into Image Files previews them, and no sidecar is made for that photo; every other photo keeps its sidecar, and develop settings are not written into the file.
  - The filter bar's Metadata status choice (there once a photo's image file was checked) shows the photos changed in the catalog and not yet saved to the file, or in another state as last checked, judged over the categories chosen for image-file metadata, so the waiting photos can be selected and flushed together.
  - A smart collection or saved filter using the new choice is not understood by older versions of the app.
