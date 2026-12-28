/** What a request that sends the picture `file` carries: the file as it is, under its own type */
export const pictureUpload = (file: File) => ({
  // the API documents an image body as a string, which a file is not
  body: file as never,
  headers: { "Content-Type": file.type },
  bodySerializer: (body: unknown) => body as BodyInit
});
